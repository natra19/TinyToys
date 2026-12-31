//! Which top-level window is at a point or in front, and whose it is: "Find window".

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, GetForegroundWindow,
    GetWindowThreadProcessId, WindowFromPoint,
};
use windows::core::w;

/// The class Windows draws in place of a window that does not answer.
const GHOST_CLASS: &str = "Ghost";
const FRAME_CLASS: &str = "ApplicationFrameWindow";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    /// The top-level window and the process it stands for. For the frame of a packaged app
    /// that is the app inside, or the frame host while the app is suspended or minimized.
    Window {
        window: isize,
        pid: u32,
    },
    /// Windows' stand-in for a window that is not responding; its process is unknown.
    Ghost,
    Nothing,
}

/// The pointer in physical screen pixels.
pub fn cursor_position() -> Option<(i32, i32)> {
    let mut point = POINT::default();
    // SAFETY: a valid out pointer.
    unsafe { GetCursorPos(&mut point) }.ok()?;
    Some((point.x, point.y))
}

/// The window at a point in physical screen pixels. Hidden and disabled windows are passed
/// through.
pub fn window_at(x: i32, y: i32) -> Picked {
    // SAFETY: a plain value.
    picked(unsafe { WindowFromPoint(POINT { x, y }) })
}

pub fn foreground_window() -> Picked {
    // SAFETY: no preconditions.
    picked(unsafe { GetForegroundWindow() })
}

fn picked(window: HWND) -> Picked {
    if window.0.is_null() {
        return Picked::Nothing;
    }
    // SAFETY: any handle value may be asked about.
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    let window = if root.0.is_null() { window } else { root };
    if is_ghost(window) {
        return Picked::Ghost;
    }
    let app = hosted_app(window).map(|(_, pid)| pid);
    match app.unwrap_or_else(|| process_id(window)) {
        0 => Picked::Nothing,
        pid => Picked::Window {
            window: window.0 as isize,
            pid,
        },
    }
}

fn class(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn process_id(window: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: any handle value may be asked about; `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    pid
}

pub(crate) fn is_ghost(window: HWND) -> bool {
    class(window) == GHOST_CLASS
}

/// The app's own window inside a frame host window, and its process. `None` for a window of
/// any other kind.
pub(crate) fn hosted_app(window: HWND) -> Option<(HWND, u32)> {
    (class(window) == FRAME_CLASS)
        .then(|| hosted(window))
        .flatten()
}

fn hosted(frame: HWND) -> Option<(HWND, u32)> {
    let host = process_id(frame);
    // SAFETY: static class name; any handle value may be searched.
    let child =
        unsafe { FindWindowExW(Some(frame), None, w!("Windows.UI.Core.CoreWindow"), None) }.ok()?;
    let pid = process_id(child);
    (pid != 0 && pid != host).then_some((child, pid))
}

#[cfg(test)]
mod tests;
