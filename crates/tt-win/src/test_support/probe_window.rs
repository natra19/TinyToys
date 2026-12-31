//! A plain window of this thread and questions about any window, for tests on a hidden
//! desktop.

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GWL_EXSTYLE,
    GetLayeredWindowAttributes, GetWindowLongPtrW, GetWindowRect, IsWindow,
    LAYERED_WINDOW_ATTRIBUTES_FLAGS, MINMAXINFO, RegisterClassW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, SendMessageW, SetWindowLongPtrW, WM_DPICHANGED, WM_GETMINMAXINFO,
    WNDCLASSW, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
    WS_EX_TRANSPARENT, WS_POPUP, WS_VISIBLE, WindowFromPoint,
};
use windows::core::{PCWSTR, w};

use super::hidden_desktop::desktop_name;
use crate::handle::{hwnd, wide};
use crate::window_style::{Point, Rect};

/// How long a window gets to answer a question.
const ANSWER_WAIT_MS: u32 = 2000;

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// A visible popup standing for "the program under the overlay". Only on a hidden desktop.
pub struct ProbeWindow(isize);

impl ProbeWindow {
    pub fn open(rect: Rect) -> windows::core::Result<Self> {
        assert!(
            desktop_name()?.starts_with("tt-hidden-"),
            "probe windows are for hidden desktops only"
        );
        // SAFETY: static class name and procedure; registering twice fails harmlessly.
        let window = unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            let class = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("TinyToys_Probe"),
                ..Default::default()
            };
            RegisterClassW(&class);
            CreateWindowExW(
                Default::default(),
                w!("TinyToys_Probe"),
                None,
                WS_POPUP | WS_VISIBLE,
                rect.x,
                rect.y,
                rect.width,
                rect.height,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        Ok(Self(window.0 as isize))
    }

    pub fn id(&self) -> isize {
        self.0
    }
}

impl Drop for ProbeWindow {
    fn drop(&mut self) {
        // SAFETY: created on this thread (tests keep it there).
        let _ = unsafe { DestroyWindow(hwnd(self.0)) };
    }
}

/// The extended styles the overlay is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowStyles {
    pub transparent: bool,
    pub layered: bool,
    pub no_activate: bool,
    pub tool: bool,
    pub app: bool,
    pub topmost: bool,
}

pub fn window_styles(window: isize) -> WindowStyles {
    // SAFETY: any handle value may be queried.
    let style = unsafe { GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) } as u32;
    let has = |bit: u32| style & bit != 0;
    WindowStyles {
        transparent: has(WS_EX_TRANSPARENT.0),
        layered: has(WS_EX_LAYERED.0),
        no_activate: has(WS_EX_NOACTIVATE.0),
        tool: has(WS_EX_TOOLWINDOW.0),
        app: has(WS_EX_APPWINDOW.0),
        topmost: has(WS_EX_TOPMOST.0),
    }
}

/// Writes an extended style with only the taskbar button, as a toolkit that knows nothing of
/// the overlay would.
pub fn write_bare_styles(window: isize) {
    // SAFETY: a plain style write; a bad handle does nothing.
    unsafe { SetWindowLongPtrW(hwnd(window), GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize) };
}

/// The uniform alpha of a layered window.
pub fn layered_alpha(window: isize) -> Option<u8> {
    let (mut key, mut alpha) = (COLORREF(0), 0u8);
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    let target = hwnd(window);
    // SAFETY: valid out pointers.
    unsafe {
        GetLayeredWindowAttributes(target, Some(&mut key), Some(&mut alpha), Some(&mut flags))
    }
    .ok()
    .map(|()| alpha)
}

/// The window a click at `at` would go to.
pub fn window_at(at: Point) -> isize {
    // SAFETY: no preconditions.
    unsafe { WindowFromPoint(POINT { x: at.x, y: at.y }) }.0 as isize
}

/// The active window of this thread.
pub fn active_window() -> isize {
    // SAFETY: no preconditions.
    unsafe { GetActiveWindow() }.0 as isize
}

pub fn window_exists(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsWindow(Some(hwnd(window))) }.as_bool()
}

/// The top-level window of this desktop with exactly this title, hidden ones too.
pub fn window_titled(title: &str) -> Option<isize> {
    let title = wide(title);
    // SAFETY: a NUL-terminated title that outlives the call.
    unsafe { FindWindowW(None, PCWSTR(title.as_ptr())) }
        .ok()
        .map(|window| window.0 as isize)
}

/// The DPI Windows reports for the window.
pub fn window_dpi(window: isize) -> u32 {
    // SAFETY: any handle value may be queried.
    unsafe { GetDpiForWindow(hwnd(window)) }
}

/// The smallest size the window says a user can drag it to, frame included, in physical
/// pixels; `None` if it does not answer or names none. `SetWindowPos` is not held to it.
pub fn min_track_size(window: isize) -> Option<(i32, i32)> {
    let mut info = MINMAXINFO::default();
    // SAFETY: the struct outlives the call; Windows copies it to and from another process.
    let sent = unsafe {
        SendMessageTimeoutW(
            hwnd(window),
            WM_GETMINMAXINFO,
            WPARAM(0),
            LPARAM(&raw mut info as isize),
            SMTO_ABORTIFHUNG,
            ANSWER_WAIT_MS,
            None,
        )
    };
    let size = info.ptMinTrackSize;
    (sent.0 != 0 && size.x > 0 && size.y > 0).then_some((size.x, size.y))
}

/// Sends what a move to a monitor of `dpi` would send, with the size scaled from `logical`.
pub fn send_dpi_change(window: isize, dpi: u32, logical: (f32, f32)) {
    let mut suggested = RECT::default();
    // SAFETY: valid out pointer.
    if unsafe { GetWindowRect(hwnd(window), &mut suggested) }.is_err() {
        return;
    }
    let scale = dpi as f32 / 96.0;
    suggested.right = suggested.left + (logical.0 * scale).round() as i32;
    suggested.bottom = suggested.top + (logical.1 * scale).round() as i32;
    let both = (dpi | (dpi << 16)) as usize;
    // SAFETY: the RECT outlives the synchronous call.
    unsafe {
        SendMessageW(
            hwnd(window),
            WM_DPICHANGED,
            Some(WPARAM(both)),
            Some(LPARAM(&raw const suggested as isize)),
        )
    };
}
