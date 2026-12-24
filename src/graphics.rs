//! Which graphics API the window is drawn with on Windows, and finding out whether it worked.
//!
//! eframe's default has wgpu create Vulkan, Direct3D 12 and OpenGL instances at once and list
//! the adapters of all three, even where Direct3D 12 alone would draw the window. A broken Vulkan
//! layer (from a screen recorder or an overlay) or OpenGL driver then crashes or hangs the
//! process inside the driver, before the first frame. eframe keeps the window hidden until that
//! frame is painted, so the app just never appears, and there is no Rust panic or error to
//! report.
//!
//! So the window is drawn with one API at a time, in [`ORDER`]: first Direct3D 12 on a hardware
//! adapter, which every Windows 10 machine with a current driver has. An API that fails cleanly
//! (no adapter, no device) is followed by the next one in the same start. One that crashes or
//! hangs cannot be, so the start is noted (`trying`) in [`STATE_FILE`] before the window opens
//! and cleared (`ok`) once the window is shown: a start that finds the note left over takes the
//! next API. A start that hangs is reported after [`HANG_TIMEOUT`], with an offer to start again
//! with the next API.
//!
//! `WGPU_BACKEND` in the environment overrides all of this: eframe then chooses as it does by
//! default.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;

/// The file in the app's [`open_draw_chemistry::user_dir`] that keeps the API that last showed
/// the window and the one a start is trying.
pub const STATE_FILE: &str = "graphics.txt";

/// How long a start may go without showing its window before the user is asked about it.
pub const HANG_TIMEOUT: Duration = Duration::from_secs(20);

/// A graphics API the window can be drawn with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// Direct3D 12 on a hardware adapter (not WARP, the software one: [`Api::Any`] has that).
    Dx12,
    Vulkan,
    Gl,
    /// eframe's own choice among all of them, as before this module existed.
    Any,
}

/// The order the APIs are tried in.
pub const ORDER: [Api; 4] = [Api::Dx12, Api::Vulkan, Api::Gl, Api::Any];

impl Api {
    fn key(self) -> &'static str {
        match self {
            Api::Dx12 => "dx12",
            Api::Vulkan => "vulkan",
            Api::Gl => "gl",
            Api::Any => "any",
        }
    }

    fn from_key(key: &str) -> Option<Api> {
        ORDER.into_iter().find(|api| api.key() == key)
    }

    /// The API's name, for messages (the same in every language).
    pub fn name(self) -> &'static str {
        match self {
            Api::Dx12 => "Direct3D 12",
            Api::Vulkan => "Vulkan",
            Api::Gl => "OpenGL",
            Api::Any => "Direct3D 12 (WARP), Vulkan or OpenGL",
        }
    }

    fn backends(self) -> wgpu::Backends {
        match self {
            Api::Dx12 => wgpu::Backends::DX12,
            Api::Vulkan => wgpu::Backends::VULKAN,
            Api::Gl => wgpu::Backends::GL,
            Api::Any => wgpu::Backends::PRIMARY | wgpu::Backends::GL,
        }
    }

    /// The API after this one in [`ORDER`].
    pub fn next(self) -> Option<Api> {
        let at = ORDER.iter().position(|&api| api == self)?;
        ORDER.get(at + 1).copied()
    }

    fn index(self) -> u8 {
        ORDER.iter().position(|&api| api == self).unwrap_or(0) as u8
    }
}

/// What [`STATE_FILE`] keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The API that last showed the window.
    pub ok: Option<Api>,
    /// The API a start was trying when it last wrote the file: left over, that start crashed
    /// or hung before showing the window.
    pub trying: Option<Api>,
}

impl State {
    /// Read the file's text. Unknown lines and values are ignored, so a damaged file only loses
    /// what it says.
    pub fn parse(text: &str) -> State {
        let mut state = State::default();
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let api = Api::from_key(value.trim());
            match key.trim() {
                "ok" => state.ok = api,
                "trying" => state.trying = api,
                _ => {}
            }
        }
        state
    }

    /// The file's text, with `adapter` (the adapter that showed the window) as a note for
    /// whoever reads it.
    pub fn text(&self, adapter: Option<&str>) -> String {
        let mut text = String::new();
        if let Some(api) = self.ok {
            text.push_str(&format!("ok={}\n", api.key()));
        }
        if let Some(api) = self.trying {
            text.push_str(&format!("trying={}\n", api.key()));
        }
        if let Some(adapter) = adapter {
            text.push_str(&format!("adapter={}\n", adapter.replace(['\r', '\n'], " ")));
        }
        text
    }

    /// The API this start should use.
    pub fn choose(&self) -> Api {
        match self.trying {
            // The last start never showed its window with that one.
            Some(api) => api.next().unwrap_or(ORDER[0]),
            None => self.ok.unwrap_or(ORDER[0]),
        }
    }
}

/// The API in use, as [`Api::index`] plus one; 0 before one is chosen.
static CURRENT: AtomicU8 = AtomicU8::new(0);
/// Whether the main window has been shown.
static SHOWN: AtomicBool = AtomicBool::new(false);
/// The adapter the window is drawn on, once the app is created.
static ADAPTER: Mutex<Option<String>> = Mutex::new(None);
/// The main window's handle, once the app is created; 0 before.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// The API in use, if this module chose one.
pub fn current() -> Option<Api> {
    match CURRENT.load(Ordering::Relaxed) {
        0 => None,
        n => ORDER.get(usize::from(n) - 1).copied(),
    }
}

fn set_current(api: Api) {
    CURRENT.store(api.index() + 1, Ordering::Relaxed);
}

/// Whether the main window has been shown in this start.
pub fn shown() -> bool {
    SHOWN.load(Ordering::Relaxed)
}

/// Note the window the app was created in, which is shown after its first frame, and the
/// adapter it is drawn on (for [`STATE_FILE`] and crash reports).
pub fn note_created(cc: &eframe::CreationContext<'_>) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    if let Ok(handle) = cc.window_handle()
        && let RawWindowHandle::Win32(win32) = handle.as_raw()
    {
        WINDOW.store(win32.hwnd.get(), Ordering::Relaxed);
    }
    if let Some(render_state) = &cc.wgpu_render_state {
        let info = render_state.adapter.get_info();
        let text = format!(
            "{} ({:?}, {:?}, driver {} {})",
            info.name, info.backend, info.device_type, info.driver, info.driver_info
        );
        if let Ok(mut adapter) = ADAPTER.lock() {
            *adapter = Some(text);
        }
    }
}

/// The adapter noted by [`note_created`].
pub fn adapter() -> Option<String> {
    ADAPTER.lock().ok().and_then(|adapter| adapter.clone())
}

/// Whether `WGPU_BACKEND` chooses the API instead of this module.
fn overridden() -> bool {
    std::env::var_os("WGPU_BACKEND").is_some_and(|value| !value.is_empty())
}

fn state_path() -> Option<PathBuf> {
    open_draw_chemistry::user_dir().map(|dir| dir.join(STATE_FILE))
}

fn read_state(path: Option<&Path>) -> State {
    path.and_then(|path| std::fs::read_to_string(path).ok())
        .map(|text| State::parse(&text))
        .unwrap_or_default()
}

fn write_state(path: Option<&Path>, state: &State) {
    let Some(path) = path else {
        return;
    };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, state.text(adapter().as_deref()));
}

/// Draw `options`' window with `api`.
fn apply(options: &mut eframe::NativeOptions, api: Api) {
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = api.backends();
    if api == Api::Dx12 {
        setup.native_adapter_selector = Some(Arc::new(hardware_adapter));
    }
    options.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
}

/// The hardware adapter among `adapters` that can draw to `surface`: a discrete GPU first (an
/// integrated one with `WGPU_POWER_PREF=low`), never a software one.
fn hardware_adapter(
    adapters: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let low_power = wgpu::PowerPreference::from_env() == Some(wgpu::PowerPreference::LowPower);
    adapters
        .iter()
        .filter(|adapter| surface.is_none_or(|surface| adapter.is_surface_supported(surface)))
        .filter_map(|adapter| Some((rank(adapter.get_info().device_type, low_power)?, adapter)))
        .min_by_key(|(rank, _)| *rank)
        .map(|(_, adapter)| adapter.clone())
        .ok_or_else(|| "no Direct3D 12 hardware adapter can draw the window".to_owned())
}

/// How strongly a device type is preferred, the lowest first; `None` for a software adapter.
fn rank(device_type: wgpu::DeviceType, low_power: bool) -> Option<u8> {
    match device_type {
        wgpu::DeviceType::DiscreteGpu => Some(if low_power { 1 } else { 0 }),
        wgpu::DeviceType::IntegratedGpu => Some(if low_power { 0 } else { 1 }),
        wgpu::DeviceType::VirtualGpu => Some(2),
        wgpu::DeviceType::Other => Some(3),
        wgpu::DeviceType::Cpu => None,
    }
}

/// Run a window: `run` is `eframe::run_native` with the options it is given, which come from
/// `options` and the API chosen here. An API that fails cleanly is followed by the next.
///
/// With `watch` (the app's own start, not an OLE server's, whose window may never be shown) the
/// start is noted in [`STATE_FILE`] and watched until its window is shown.
pub fn run(
    options: impl Fn() -> eframe::NativeOptions,
    mut run: impl FnMut(eframe::NativeOptions) -> eframe::Result<()>,
    watch: bool,
) -> eframe::Result<()> {
    if overridden() {
        return run(options());
    }
    let path = state_path();
    let state = read_state(path.as_deref());
    let mut api = if watch {
        state.choose()
    } else {
        state.ok.unwrap_or(ORDER[0])
    };
    if watch {
        let path = path.clone();
        std::thread::spawn(move || watchdog::watch(path));
    }
    loop {
        set_current(api);
        if watch {
            write_state(
                path.as_deref(),
                &State {
                    ok: state.ok,
                    trying: Some(api),
                },
            );
        }
        let mut native = options();
        apply(&mut native, api);
        match run(native) {
            Err(eframe::Error::Wgpu(error)) if !shown() => match api.next() {
                Some(next) => {
                    eprintln!("{}: {error}; trying {}", api.name(), next.name());
                    api = next;
                }
                None => return Err(eframe::Error::Wgpu(error)),
            },
            result => return result,
        }
    }
}

/// Marks the start a success once its window is shown, and asks the user what to do if it is
/// not shown in [`HANG_TIMEOUT`].
mod watchdog {
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Instant;

    use open_draw_chemistry::{APP_NAME, t};
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetCurrentThreadId, TerminateProcess,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumThreadWindows, IDOK, IsWindowVisible, MB_ICONWARNING, MB_OKCANCEL, MB_SETFOREGROUND,
        MessageBoxW, PostMessageW, WM_CLOSE,
    };
    use windows::core::{BOOL, HSTRING};

    use super::{ORDER, SHOWN, State, current, write_state};

    /// The thread asking about a hang, while it asks.
    static ASKING: AtomicU32 = AtomicU32::new(0);

    pub fn watch(path: Option<PathBuf>) {
        let start = Instant::now();
        let mut asked = false;
        loop {
            std::thread::sleep(std::time::Duration::from_millis(200));
            if window_shown() {
                SHOWN.store(true, Ordering::Relaxed);
                let state = State {
                    ok: current(),
                    trying: None,
                };
                write_state(path.as_deref(), &state);
                close_question();
                return;
            }
            // Debug builds are run by scripts and from terminals, like `crate::fatal`'s dialogs.
            if cfg!(not(debug_assertions)) && !asked && start.elapsed() >= super::HANG_TIMEOUT {
                asked = true;
                std::thread::spawn(ask);
            }
        }
    }

    /// Tell the user the window has not appeared, and on OK start again with the next API (the
    /// state file still says this one is being tried, so the new start takes the next).
    fn ask() {
        let api = current().unwrap_or(ORDER[0]);
        let next = api.next().unwrap_or(ORDER[0]);
        let text = t!(
            "graphics.hang",
            app = APP_NAME,
            seconds = super::HANG_TIMEOUT.as_secs(),
            api = api.name(),
            next = next.name()
        );
        // SAFETY: no preconditions.
        ASKING.store(unsafe { GetCurrentThreadId() }, Ordering::Relaxed);
        // SAFETY: both strings are valid, NUL-terminated UTF-16 for the duration of the call.
        let answer = unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                &HSTRING::from(APP_NAME),
                MB_OKCANCEL | MB_ICONWARNING | MB_SETFOREGROUND,
            )
        };
        ASKING.store(0, Ordering::Relaxed);
        if answer != IDOK || SHOWN.load(Ordering::Relaxed) {
            return;
        }
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .args(std::env::args_os().skip(1))
                .spawn();
        }
        // Not `exit`: the main thread is stuck in the driver, maybe holding locks that exit's
        // clean-up would wait for.
        // SAFETY: ends this process; the pseudo-handle needs no closing.
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    }

    /// Close the question once the window has appeared after all: Cancel, keep the app.
    fn close_question() {
        let thread = ASKING.load(Ordering::Relaxed);
        if thread == 0 {
            return;
        }
        unsafe extern "system" fn close(hwnd: HWND, _: LPARAM) -> BOOL {
            // SAFETY: posting to a window of this process.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            true.into()
        }
        // SAFETY: the callback only posts a message.
        let _ = unsafe { EnumThreadWindows(thread, Some(close), LPARAM(0)) };
    }

    /// Whether the main window is visible: eframe shows it once its first frame is painted.
    /// (Not any window of the process: winit's hidden message window counts as visible.)
    fn window_shown() -> bool {
        let window = super::WINDOW.load(Ordering::Relaxed);
        // SAFETY: IsWindowVisible accepts any handle, also one whose window is gone.
        window != 0 && unsafe { IsWindowVisible(HWND(window as *mut _)) }.as_bool()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_first_start_tries_direct3d_12() {
        assert_eq!(State::default().choose(), Api::Dx12);
    }

    #[test]
    fn a_start_keeps_the_api_that_last_showed_the_window() {
        let state = State {
            ok: Some(Api::Vulkan),
            trying: None,
        };
        assert_eq!(state.choose(), Api::Vulkan);
    }

    #[test]
    fn a_start_after_one_that_never_showed_its_window_takes_the_next_api() {
        let after = |api| {
            State {
                ok: Some(Api::Dx12),
                trying: Some(api),
            }
            .choose()
        };
        assert_eq!(after(Api::Dx12), Api::Vulkan);
        assert_eq!(after(Api::Vulkan), Api::Gl);
        assert_eq!(after(Api::Gl), Api::Any);
        // Every one has failed: round again.
        assert_eq!(after(Api::Any), Api::Dx12);
    }

    #[test]
    fn the_state_file_reads_back_what_was_written() {
        let state = State {
            ok: Some(Api::Gl),
            trying: Some(Api::Any),
        };
        let text = state.text(Some("Some GPU\n(Dx12)"));
        assert_eq!(text.lines().count(), 3);
        assert_eq!(State::parse(&text), state);
    }

    #[test]
    fn a_damaged_state_file_loses_only_what_it_cannot_say() {
        let state = State::parse("ok=metal\ntrying = vulkan\ngarbage\n=\n");
        assert_eq!(
            state,
            State {
                ok: None,
                trying: Some(Api::Vulkan),
            }
        );
    }

    #[test]
    fn software_adapters_are_never_chosen_for_direct3d_12() {
        assert_eq!(rank(wgpu::DeviceType::Cpu, false), None);
        assert!(
            rank(wgpu::DeviceType::DiscreteGpu, false)
                < rank(wgpu::DeviceType::IntegratedGpu, false)
        );
        assert!(
            rank(wgpu::DeviceType::IntegratedGpu, true) < rank(wgpu::DeviceType::DiscreteGpu, true)
        );
    }
}
