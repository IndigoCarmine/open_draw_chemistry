//! Keeps the main window no larger than the GPU can draw (Windows).
//!
//! eframe gives the window a wgpu surface the size of its client area, and wgpu ends the process
//! when that is over the device's largest texture side (8192 pixels by default): "`Surface` width
//! and height must be within the maximum supported texture size". Windows lets a window be far
//! larger than that: another program's `MoveWindow`/`SetWindowPos` (32728 pixels tall, say), or
//! a window stretched over several monitors. A maximum inner size (`ViewportCommand::MaxInnerSize`)
//! does not stop it: winit answers `WM_WINDOWPOSCHANGING` itself, without `DefWindowProc`, so the
//! maximum only holds the user's dragging of the frame. So the window is subclassed, and every
//! change of its size is cut down to the limit before it happens.

use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_NOSIZE, WINDOWPOS, WM_NCDESTROY, WM_WINDOWPOSCHANGING,
};

/// This subclass among any others of the window.
const SUBCLASS_ID: usize = 0x0DC5_712E;

thread_local! {
    /// The window and the limit the subclass was last installed with: it is installed once.
    static LIMITED: Cell<Option<(usize, u32)>> = const { Cell::new(None) };
}

/// Hold `frame`'s window to `max_side` pixels each way. Cheap to call every frame: the window is
/// subclassed the first time, and again only when the limit changes. Must be called on the
/// window's own thread (eframe's UI thread).
pub(super) fn limit(frame: &eframe::Frame, max_side: u32) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = frame.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win32) = handle.as_raw() else {
        return;
    };
    let hwnd = win32.hwnd.get();
    if LIMITED.get() == Some((hwnd as usize, max_side)) {
        return;
    }
    if install(HWND(hwnd as *mut _), max_side) {
        LIMITED.set(Some((hwnd as usize, max_side)));
    }
}

/// Subclass `hwnd` so its size never goes over `max_side`; installing it again replaces the
/// limit. Whether it was installed.
fn install(hwnd: HWND, max_side: u32) -> bool {
    // SAFETY: `hwnd` is a window of this thread (`limit`'s caller's contract), and the
    // subclass procedure removes itself before the window is gone (`WM_NCDESTROY`).
    unsafe { SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, max_side as usize) }
        .as_bool()
}

/// Cut a size change in `pos` down to `max_side` each way. The window's frame is part of the
/// size, so the client area, which the surface is made from, is then smaller still.
fn limit_window_pos(pos: &mut WINDOWPOS, max_side: u32) {
    if pos.flags.contains(SWP_NOSIZE) {
        return;
    }
    let max_side = i32::try_from(max_side).unwrap_or(i32::MAX);
    pos.cx = pos.cx.min(max_side);
    pos.cy = pos.cy.min(max_side);
}

unsafe extern "system" fn subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    max_side: usize,
) -> LRESULT {
    match msg {
        WM_WINDOWPOSCHANGING => {
            // SAFETY: for this message `lparam` points at the position about to be applied,
            // which the window may change.
            let pos = unsafe { &mut *(lparam.0 as *mut WINDOWPOS) };
            limit_window_pos(pos, u32::try_from(max_side).unwrap_or(u32::MAX));
        }
        WM_NCDESTROY => {
            // SAFETY: removes this subclass from its own window, as the window is destroyed.
            let _ = unsafe { RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID) };
            LIMITED.set(None);
        }
        _ => {}
    }
    // SAFETY: passes the message on to the window's own procedure (winit's).
    unsafe { DefSubclassProc(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect,
        GetWindowRect, MoveWindow, RegisterClassW, SWP_NOMOVE, WINDOW_EX_STYLE, WNDCLASSW,
        WS_OVERLAPPEDWINDOW,
    };
    use windows::core::w;

    fn pos(cx: i32, cy: i32) -> WINDOWPOS {
        WINDOWPOS {
            cx,
            cy,
            flags: SWP_NOMOVE,
            ..Default::default()
        }
    }

    /// A size over the limit is cut down to it, each side on its own; one within it is kept.
    #[test]
    fn a_size_over_the_limit_is_cut_down_to_it() {
        let mut huge = pos(1484, 32728);
        limit_window_pos(&mut huge, 8192);
        assert_eq!((huge.cx, huge.cy), (1484, 8192));

        let mut both = pos(9000, 9000);
        limit_window_pos(&mut both, 8192);
        assert_eq!((both.cx, both.cy), (8192, 8192));

        let mut fits = pos(1280, 820);
        limit_window_pos(&mut fits, 8192);
        assert_eq!((fits.cx, fits.cy), (1280, 820));
    }

    /// A move that leaves the size alone carries no size to limit, whatever is in it.
    #[test]
    fn a_move_without_a_size_is_left_alone() {
        let mut moved = WINDOWPOS {
            cx: 0,
            cy: 99_999,
            flags: SWP_NOSIZE,
            ..Default::default()
        };
        limit_window_pos(&mut moved, 8192);
        assert_eq!((moved.cx, moved.cy), (0, 99_999));
    }

    /// Answers `WM_WINDOWPOSCHANGING` itself, as winit does, so Windows holds the window to
    /// nothing: a size from `MoveWindow` is taken as it is.
    unsafe extern "system" fn like_winit(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_WINDOWPOSCHANGING {
            return LRESULT(0);
        }
        // SAFETY: the default handling of a message for this test's own window.
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }

    /// The window's outer and client sizes after `MoveWindow` asks for `width` x `height`.
    fn move_to(hwnd: HWND, width: i32, height: i32) -> ((i32, i32), (i32, i32)) {
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        // SAFETY: `hwnd` is the test's live window and the rects are owned locals.
        unsafe {
            MoveWindow(hwnd, 0, 0, width, height, false).unwrap();
            GetWindowRect(hwnd, &mut outer).unwrap();
            GetClientRect(hwnd, &mut client).unwrap();
        }
        (
            (outer.right - outer.left, outer.bottom - outer.top),
            (client.right, client.bottom),
        )
    }

    /// The crash this guards against: a window that takes another program's `MoveWindow` to
    /// 1484 x 32728 as it is (as winit's does) keeps within the limit once subclassed, client
    /// area and all.
    #[test]
    fn another_programs_move_window_cannot_make_the_window_too_large() {
        // SAFETY: registers and creates a hidden window of this test's own class, on this
        // thread, and destroys it at the end.
        unsafe {
            let instance = GetModuleHandleW(None).unwrap();
            let class = w!("OpenDrawChemistryWindowSizeTest");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(like_winit),
                hInstance: instance.into(),
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class,
                w!("window size test"),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                640,
                480,
                None,
                None,
                Some(instance.into()),
                None,
            )
            .unwrap();

            // Without the subclass the size is taken as asked: the test reproduces the crash's
            // window.
            let (outer, _) = move_to(hwnd, 1484, 32728);
            assert_eq!(outer, (1484, 32728));

            assert!(install(hwnd, 8192));
            let (outer, client) = move_to(hwnd, 1484, 32728);
            assert_eq!(outer, (1484, 8192));
            assert!(client.0 <= 8192 && client.1 <= 8192, "client {client:?}");
            // An ordinary size is untouched.
            let (outer, _) = move_to(hwnd, 1280, 820);
            assert_eq!(outer, (1280, 820));

            DestroyWindow(hwnd).unwrap();
        }
    }
}
