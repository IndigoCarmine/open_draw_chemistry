//! The last-resort error screen: a native message box for a failure that leaves no window to
//! show it in. A release build has no console on Windows, so without it a start that fails (no
//! usable graphics device, say) or a panic just looks like the app never opening.
//!
//! Nothing here goes through egui or wgpu, which are what may have failed.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use open_draw_chemistry::recovery::crash;
use open_draw_chemistry::{APP_NAME, i18n, io, t};

/// Debug builds are run from a terminal (their output goes to it) and by scripts that wait for
/// the process to exit, so only release builds stop on a dialog.
const DIALOG: bool = cfg!(not(debug_assertions));

/// Report that the app could not start: on stderr (as before) and, in a release build, in a
/// message box saying what is missing and what to do about it.
pub fn startup_failed(error: &eframe::Error) {
    eprintln!("Error: {error:?}");
    if !DIALOG {
        return;
    }
    let mut text = t!("fatal.startup", app = APP_NAME);
    // wgpu tries Vulkan, Direct3D 12 (hardware, then the software adapter) and OpenGL, and
    // loads their libraries at run time: this is every one of them missing or unusable.
    if matches!(error, eframe::Error::Wgpu(_)) {
        text.push_str("\n\n");
        text.push_str(t!("fatal.graphics"));
    }
    text.push_str("\n\n");
    text.push_str(&t!("fatal.details", error = error));
    message_box(&text);
}

/// Report a panic on the main thread, which ends the app: a crash report in the user's folder
/// (see [`crash`]), which the next start mentions. In a release build one before the window was
/// shown is told at once as well: the next start may end the same way, and never show the notice.
///
/// Once there is a window nothing more is shown from here, on any OS: the app is in the middle of
/// a frame or of an event of the OS's, and a window that hangs with a box is worse than one that
/// goes.
pub fn install_panic_hook() {
    let main_thread = std::thread::current().id();
    let default_hook = std::panic::take_hook();
    let reported = AtomicBool::new(false);
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        // A worker's panic is its job's failure, which the app reports itself, and one in a
        // guarded read is a file that could not be read: neither ends the app.
        if std::thread::current().id() != main_thread || io::panic_is_caught() {
            return;
        }
        // Where the OS called the app the panic cannot unwind, which is another panic.
        if reported.swap(true, Ordering::SeqCst) {
            return;
        }
        let report =
            crash::default_dir().and_then(|dir| crash::record(&dir, &crash::report(info)).ok());
        if DIALOG && !crash::window_shown() {
            message_box_aside(notice(&info.to_string(), report.as_deref()));
        }
    }));
}

/// What a message box says of `info`, which ended the app, and of its `report`.
///
/// The text is embedded rather than looked up in a catalog: the panic may have come from loading
/// the catalogs.
fn notice(info: &str, report: Option<&Path>) -> String {
    let (intro, saved) = match i18n::language() {
        i18n::Lang::Ja => (
            "内部エラーが発生したため終了します。", // i18n-allow: must not use the catalog
            "エラーの記録を保存しました:",          // i18n-allow: must not use the catalog
        ),
        _ => (
            "An internal error occurred and the app has to close.",
            "A report was saved to:",
        ),
    };
    let mut text = format!("{APP_NAME}\n\n{intro}\n\n{info}");
    if let Some(report) = report {
        text.push_str(&format!("\n\n{saved}\n{}", report.display()));
    }
    text
}

/// Report a crash the app cannot catch on Windows: an exception no Rust code handles (an access
/// violation in a graphics driver, say), which ends the process without a panic. Like a panic
/// on the main thread it leaves a crash report, which the next start mentions, and, before the
/// window was shown, a message box, saying which module failed and that the next start draws
/// with another graphics API (see `crate::graphics`). macOS and Linux record such a crash
/// themselves.
#[cfg(windows)]
pub fn install_crash_filter() {
    use windows::Win32::System::Diagnostics::Debug::SetUnhandledExceptionFilter;
    // SAFETY: installs a function that stays valid for the life of the process.
    unsafe { SetUnhandledExceptionFilter(Some(on_unhandled_exception)) };
}

#[cfg(windows)]
unsafe extern "system" fn on_unhandled_exception(
    info: *const windows::Win32::System::Diagnostics::Debug::EXCEPTION_POINTERS,
) -> i32 {
    /// Let the OS go on ending the process (and Windows Error Reporting record it).
    const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
    /// The stack has no room for a report: Rust has already said so on stderr.
    const STATUS_STACK_OVERFLOW: u32 = 0xC000_00FD;

    static REPORTED: AtomicBool = AtomicBool::new(false);
    if REPORTED.swap(true, Ordering::SeqCst) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    // SAFETY: the OS passes valid exception pointers for the duration of the call.
    let Some(record) =
        (unsafe { info.as_ref() }).and_then(|i| unsafe { i.ExceptionRecord.as_ref() })
    else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    let code = record.ExceptionCode.0 as u32;
    if code == STATUS_STACK_OVERFLOW {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let address = record.ExceptionAddress;
    let module = module_of(address);
    let api = crate::graphics::current().map_or("-", |api| api.name());
    let adapter = crate::graphics::adapter().unwrap_or_else(|| "-".to_owned());
    let shown = crate::graphics::shown();
    let info = format!(
        "Exception 0x{code:08X} ({name}) at {address:?} in {module}\n\
         Graphics: {api} on {adapter}; window shown: {shown}",
        name = exception_name(code),
    );
    let report =
        crash::default_dir().and_then(|dir| crash::record(&dir, &crash::report(&info)).ok());
    if !DIALOG || shown {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let next = if i18n::language() == i18n::Lang::Ja {
        "画面を表示する前に、グラフィックスドライバーの中で止まりました。次回は別の描画方式で起動します。" // i18n-allow: must not use the catalog
    } else {
        "It stopped inside the graphics driver before showing its window. The next start draws with another graphics API."
    };
    let text = notice(&format!("{info}\n\n{next}"), report.as_deref());
    message_box_aside(text);
    EXCEPTION_CONTINUE_SEARCH
}

/// The file of the module (executable or DLL) that holds `address`.
#[cfg(windows)]
fn module_of(address: *const std::ffi::c_void) -> String {
    use windows::Win32::Foundation::HMODULE;
    use windows::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    use windows::core::PCWSTR;

    let mut module = HMODULE::default();
    // SAFETY: with FROM_ADDRESS the name argument is read as an address, which need not be
    // valid memory; `module` is a valid out pointer.
    let found = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(address.cast()),
            &mut module,
        )
    };
    if found.is_err() {
        return "an unknown module".to_owned();
    }
    let mut name = [0u16; 1024];
    // SAFETY: the buffer is valid for its length.
    let len = unsafe { GetModuleFileNameW(Some(module), &mut name) } as usize;
    String::from_utf16_lossy(&name[..len])
}

/// The usual name of an exception code.
#[cfg(windows)]
fn exception_name(code: u32) -> &'static str {
    match code {
        0xC000_0005 => "access violation",
        0xC000_001D => "illegal instruction",
        0xC000_0094 => "integer division by zero",
        0xC000_0096 => "privileged instruction",
        0xC000_0374 => "heap corruption",
        0xC000_0409 => "stack buffer overrun",
        0x8000_0003 => "breakpoint",
        _ => "exception",
    }
}

/// [`message_box`] while the main thread is failing, which waits for it: from a thread of its own,
/// so that it neither hands the app's window messages to code in the middle of unwinding nor needs
/// the stack that failed.
fn message_box_aside(text: String) {
    #[cfg(not(target_os = "macos"))]
    let show = move || message_box(&text);
    // AppKit's alert, which `message_box` shows, is the main thread's only.
    #[cfg(target_os = "macos")]
    let show = move || system_alert(&text);
    let _ = std::thread::spawn(show).join();
}

/// An alert that macOS shows by itself, from any thread and without the app's event loop.
#[cfg(target_os = "macos")]
fn system_alert(text: &str) {
    use objc2_core_foundation::{CFString, CFUserNotification, kCFUserNotificationStopAlertLevel};
    let (title, text) = (CFString::from_str(APP_NAME), CFString::from_str(text));
    let mut answer = 0;
    // SAFETY: the strings outlive the call, and `answer` is there to be written to.
    unsafe {
        CFUserNotification::display_alert(
            0.0,
            kCFUserNotificationStopAlertLevel,
            None,
            None,
            None,
            Some(&title),
            Some(&text),
            None,
            None,
            None,
            &mut answer,
        );
    }
}

#[cfg(windows)]
fn message_box(text: &str) {
    use windows::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };
    use windows::core::HSTRING;

    // SAFETY: both strings are valid, NUL-terminated UTF-16 for the duration of the call.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            &HSTRING::from(APP_NAME),
            MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
        );
    }
}

/// Best effort: rfd's dialog needs a desktop portal or zenity on Linux, and shows nothing
/// without them.
#[cfg(not(windows))]
fn message_box(text: &str) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(APP_NAME)
        .set_description(text)
        .show();
}
