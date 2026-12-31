// No console window on Windows, in any build: a console program started without one (by COM
// for the OLE server's `-Embedding`, or from Explorer) gets a new, black console window. Output
// and panics still reach the terminal the app is run from (see `console`).
#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

use open_draw_chemistry::ole_server::{self, script::Script};
use open_draw_chemistry::{APP_NAME, OpenDrawApp, acauda};

mod fatal;
#[cfg(windows)]
mod graphics;

/// The window/taskbar icon, embedded at compile time — the source tree is not
/// present on an end user's machine, so it cannot be loaded from disk.
const ICON_BYTES: &[u8] = include_bytes!("../resources/icon.png");

fn load_icon() -> Option<egui::IconData> {
    let image = image::load_from_memory_with_format(ICON_BYTES, image::ImageFormat::Png).ok()?;
    let rgba = image.into_rgba8();
    let (width, height) = rgba.dimensions();

    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

fn native_options() -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_inner_size([1280.0, 820.0])
        .with_min_inner_size([640.0, 420.0]);

    if let Some(icon) = load_icon() {
        viewport = viewport.with_icon(icon);
    }

    eframe::NativeOptions {
        viewport,
        // The 3D viewer renders through wgpu; glow (the default) has no render state for it.
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    }
}

/// A failed start gets an error screen of its own (see `fatal`): the window that would have
/// shown it never opened.
fn main() -> ExitCode {
    #[cfg(windows)]
    console::attach_to_parent();
    fatal::install_panic_hook();
    #[cfg(windows)]
    fatal::install_crash_filter();
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            fatal::startup_failed(&error);
            ExitCode::FAILURE
        }
    }
}

fn run() -> eframe::Result<()> {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();

    // Registration writes translated verbs to the registry: use the OS language for them (the
    // app sets the user's saved choice itself once its window opens).
    #[cfg(windows)]
    open_draw_chemistry::i18n::set_language(open_draw_chemistry::i18n::Lang::system());
    #[cfg(windows)]
    if let Some(result) = ole::run(&args) {
        return result;
    }

    // Finder gives the app its files by an event, whatever it was started for.
    #[cfg(target_os = "macos")]
    open_draw_chemistry::opened::listen();

    // Started by AcaudaOffice for an embedded object (no COM: on every platform).
    match acauda::start(&args) {
        Ok(acauda::Launch::NotStarted) => {}
        Ok(acauda::Launch::Done) => return Ok(()),
        Ok(acauda::Launch::Serve(server, mut bridge)) => {
            if let Some(path) = value(&args, "--ole-log") {
                ole_server::open_log(std::path::Path::new(path));
            }
            bridge.script = test_script(&args);
            // Taken by the run that creates the app: one whose graphics fail before that leaves it
            // for the next.
            let bridge = std::cell::RefCell::new(Some(bridge));
            let result = run_window(false, |options| {
                let bridge = &bridge;
                eframe::run_native(
                    APP_NAME,
                    options,
                    Box::new(move |cc| {
                        note_created(cc);
                        let ctx = cc.egui_ctx.clone();
                        let app = OpenDrawApp::new(cc, Vec::new());
                        Ok(Box::new(match bridge.borrow_mut().take() {
                            Some(bridge) => app.with_ole(bridge, &ctx),
                            None => app,
                        }))
                    }),
                )
            });
            server.shutdown();
            return result;
        }
        Err(e) => {
            eprintln!("AcaudaOffice: {e}");
            std::process::exit(1);
        }
    }

    // An OLE registration whose executable is gone (an uninstall that could not reach this
    // user's classes, a portable copy moved or deleted; see `ole_server::register`) is removed,
    // so Office stops starting a missing server. Nothing is registered here: a start never
    // brings back what was removed. On a thread: a path on a slow network drive can block.
    #[cfg(windows)]
    std::thread::spawn(|| {
        let _ = ole_server::register::unregister_current_user_if_stale();
    });

    // Files to open, as passed by the desktop (`%F`) or a drop onto the executable.
    let files: Vec<PathBuf> = args.into_iter().map(PathBuf::from).collect();

    run_window(true, |options| {
        let files = files.clone();
        eframe::run_native(
            APP_NAME,
            options,
            Box::new(move |cc| {
                note_created(cc);
                Ok(Box::new(
                    OpenDrawApp::new(cc, files)
                        .with_shaders(cc)
                        .with_update_check()
                        .with_recovery(),
                ))
            }),
        )
    })
}

/// Run a window with `run` (`eframe::run_native` with the options it is given). On Windows the
/// graphics API is chosen and, should it fail, the next tried (see `graphics`); `watch` is for
/// the app's own start, whose window is meant to appear at once.
fn run_window(
    watch: bool,
    run: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
) -> eframe::Result<()> {
    #[cfg(windows)]
    return graphics::run(native_options, run, watch);
    #[cfg(not(windows))]
    {
        let _ = watch;
        let mut run = run;
        run(native_options())
    }
}

/// Note the window the app was created in and the adapter it is drawn on (see `graphics`).
fn note_created(cc: &eframe::CreationContext<'_>) {
    #[cfg(windows)]
    graphics::note_created(cc);
    #[cfg(not(windows))]
    let _ = cc;
}

/// The terminal a GUI-subsystem program is run from, for its output (`--register-ole`'s report,
/// `cargo run`'s log and panics).
#[cfg(windows)]
mod console {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{
        ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_ERROR_HANDLE, STD_HANDLE,
        STD_OUTPUT_HANDLE, SetStdHandle,
    };

    /// Write stdout/stderr to the parent's console when it has one and they go nowhere else.
    /// Handles the parent gave (a pipe or file: a test, a redirect) are kept; started by COM or
    /// Explorer there is no console to attach to and nothing happens.
    pub fn attach_to_parent() {
        let given = |id: STD_HANDLE| {
            // SAFETY: GetStdHandle only reads this process's standard handle table.
            unsafe { GetStdHandle(id) }
                .ok()
                .filter(|h| !h.is_invalid() && !h.0.is_null())
        };
        let handles: [(STD_HANDLE, Option<HANDLE>); 2] = [
            (STD_OUTPUT_HANDLE, given(STD_OUTPUT_HANDLE)),
            (STD_ERROR_HANDLE, given(STD_ERROR_HANDLE)),
        ];
        if handles.iter().all(|(_, h)| h.is_some()) {
            return;
        }
        // SAFETY: attaching to the parent's console has no preconditions; it fails harmlessly
        // when the parent has none.
        if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) }.is_err() {
            return;
        }
        for (id, handle) in handles {
            if let Some(handle) = handle {
                // SAFETY: `handle` is the process's own standard handle from before the attach.
                let _ = unsafe { SetStdHandle(id, handle) };
            }
        }
    }
}

/// The value after `flag` in `args`.
fn value<'a>(args: &'a [OsString], flag: &str) -> Option<&'a OsString> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
}

/// The scripted edit named by `--ole-test-script` (see `ole_server::script`).
fn test_script(args: &[OsString]) -> Option<Script> {
    let text = std::fs::read_to_string(value(args, "--ole-test-script")?).ok()?;
    match Script::parse(&text) {
        Ok(script) => Some(script),
        Err(e) => {
            ole_server::log(&format!("--ole-test-script: {e}"));
            None
        }
    }
}

/// The OLE server's command lines (Windows):
///
/// - `--register-ole [args…]` / `--unregister-ole`: register the server for the current user
///   (any further arguments are appended to the server's command line, for testing), or
///   unregister it for the current user and for any other logged-on user whose registration
///   serves from this executable (the uninstaller's command; see `ole_server::register`);
/// - `-Embedding` (from COM): serve embedded objects. `--ole-log <file>` logs what the containers
///   ask for; `--ole-own-class` stores new objects under this app's class instead of ChemDraw's
///   and `--ole-test-script <file>` applies a scripted edit (see `ole_server::script`), both
///   for testing.
#[cfg(windows)]
mod ole {
    use std::ffi::OsString;

    use open_draw_chemistry::ole_server::{self, com, register};
    use open_draw_chemistry::{APP_NAME, OpenDrawApp, t, tn};

    use super::{test_script, value};

    pub fn run(args: &[OsString]) -> Option<eframe::Result<()>> {
        let first = args.first().map(|a| a.to_string_lossy().into_owned());
        match first.as_deref() {
            Some("--register-ole") => {
                let extra: Vec<String> = args[1..]
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                match register::register_current_exe(&extra.join(" ")) {
                    Ok(r) => {
                        let keys = r.created.join(", ");
                        println!("{}", t!("ole.register.registered", keys = keys));
                        if r.treat_as {
                            println!("{}", t!("ole.register.treat_as"));
                        } else {
                            println!("{}", t!("ole.register.chemdraw_kept"));
                        }
                        if r.removed_stale_treat_as {
                            println!("{}", t!("ole.register.removed_stale_treat_as"));
                        }
                    }
                    Err(e) => {
                        eprintln!("{}", t!("ole.register.register_failed", error = e));
                        std::process::exit(1);
                    }
                }
                Some(Ok(()))
            }
            Some("--unregister-ole") => {
                let others = match register::unregister_current_user() {
                    Ok(others) => others,
                    Err(e) => {
                        eprintln!("{}", t!("ole.register.unregister_failed", error = e));
                        std::process::exit(1);
                    }
                };
                println!("{}", t!("ole.register.unregistered"));
                if others > 0 {
                    println!("{}", tn!("ole.register.unregistered_others", others));
                }
                Some(Ok(()))
            }
            _ if ole_server::is_embedding_launch(args) => Some(serve(args)),
            _ => None,
        }
    }

    fn serve(args: &[OsString]) -> eframe::Result<()> {
        if let Some(path) = value(args, "--ole-log") {
            ole_server::open_log(std::path::Path::new(path));
        }
        ole_server::log(&format!("started: {args:?}"));
        let own_class = args.iter().any(|a| a == "--ole-own-class");
        let (server, mut bridge) = match com::Server::start(own_class) {
            Ok(started) => started,
            Err(e) => {
                ole_server::log(&format!("could not start the OLE server: {e}"));
                return Ok(());
            }
        };
        bridge.script = test_script(args);
        // The window opens when a container shows an object; a container that only needed the
        // object running (or nothing at all) never sees one.
        if !server.wait_until_shown() {
            ole_server::log("no object to show; exiting");
            server.shutdown();
            return Ok(());
        }
        ole_server::log("showing the window");
        // Taken by the run that creates the app: one whose graphics fail before that leaves it
        // for the next.
        let bridge = std::cell::RefCell::new(Some(bridge));
        let result = super::run_window(false, |options| {
            let bridge = &bridge;
            eframe::run_native(
                APP_NAME,
                options,
                Box::new(move |cc| {
                    super::note_created(cc);
                    let ctx = cc.egui_ctx.clone();
                    let app = OpenDrawApp::new(cc, Vec::new());
                    Ok(Box::new(match bridge.borrow_mut().take() {
                        Some(bridge) => app.with_ole(bridge, &ctx),
                        None => app,
                    }))
                }),
            )
        });
        ole_server::log(&format!("window closed: {result:?}"));
        server.shutdown();
        ole_server::log("server stopped");
        result
    }
}
