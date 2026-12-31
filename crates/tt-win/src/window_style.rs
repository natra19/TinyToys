//! Styles, placement and monitor facts for windows, in physical pixels.

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST,
    LWA_ALPHA, STYLESTRUCT, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetLayeredWindowAttributes, SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos,
    WDA_EXCLUDEFROMCAPTURE, WM_NCDESTROY, WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};

use crate::handle::hwnd;

const DEFAULT_DPI: u32 = 96;
const TOPMOST_TRIES: u32 = 10;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    /// Moves (and only if needed shrinks) the rectangle so it lies inside `area`.
    pub fn clamped_to(self, area: Rect) -> Rect {
        let width = self.width.min(area.width);
        let height = self.height.min(area.height);
        Rect {
            x: self.x.clamp(area.x, area.x + area.width - width),
            y: self.y.clamp(area.y, area.y + area.height - height),
            width,
            height,
        }
    }

    fn from_edges(r: RECT) -> Rect {
        Rect {
            x: r.left,
            y: r.top,
            width: r.right - r.left,
            height: r.bottom - r.top,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Monitor {
    /// The area not covered by the taskbar.
    pub work: Rect,
    pub bounds: Rect,
    pub dpi: u32,
}

#[derive(Debug, thiserror::Error)]
#[error("window call failed: {0}")]
pub struct StyleError(#[from] windows::core::Error);

fn change_ex_style(window: isize, add: u32, remove: u32) -> Result<(), StyleError> {
    let target = hwnd(window);
    // SAFETY: reading and writing the extended style of a window; a bad handle
    // fails in SetWindowPos below.
    unsafe {
        let old = GetWindowLongPtrW(target, GWL_EXSTYLE);
        SetWindowLongPtrW(
            target,
            GWL_EXSTYLE,
            (old | add as isize) & !(remove as isize),
        );
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
        SetWindowPos(target, None, 0, 0, 0, 0, flags)?;
    }
    Ok(())
}

const TOOL_SUBCLASS_ID: usize = 0x5454_544c;

/// winit writes the whole extended style from its own flags, for example when the window
/// level changes; this corrects each such write.
unsafe extern "system" fn keep_tool_window(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_STYLECHANGING && w.0 as i32 == GWL_EXSTYLE.0 {
        // SAFETY: for this message `lParam` points to a STYLESTRUCT that may be changed.
        let style = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
        style.styleNew = (style.styleNew | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself from the window that is going away.
        let _ = unsafe { RemoveWindowSubclass(window, Some(keep_tool_window), TOOL_SUBCLASS_ID) };
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// No taskbar button and no Alt+Tab entry, for as long as the window lives. Apply while the
/// window is hidden, on its own thread: from another one the style is set once and not kept.
pub fn set_tool_window(window: isize) -> Result<(), StyleError> {
    // SAFETY: the procedure is static and removes itself; it fails harmlessly for a window of
    // another thread or a bad handle.
    let _ = unsafe { SetWindowSubclass(hwnd(window), Some(keep_tool_window), TOOL_SUBCLASS_ID, 0) };
    change_ex_style(window, WS_EX_TOOLWINDOW.0, WS_EX_APPWINDOW.0)
}

/// Showing or clicking the window does not take the focus.
pub fn set_no_activate(window: isize) -> Result<(), StyleError> {
    change_ex_style(window, WS_EX_NOACTIVATE.0, 0)
}

/// Leaves the window out of screenshots and recordings (Windows 10 2004 and later; older
/// systems refuse, and the caller hides the window while a frame is taken).
pub fn exclude_from_capture(window: isize) -> Result<(), StyleError> {
    // SAFETY: a bad or foreign handle returns an error.
    unsafe { SetWindowDisplayAffinity(hwnd(window), WDA_EXCLUDEFROMCAPTURE) }?;
    Ok(())
}

/// Makes the whole window see-through: `percent` of 100 is opaque. The window becomes a
/// layered one; call again after anything that rewrites its styles.
pub fn set_opacity(window: isize, percent: u8) -> Result<(), StyleError> {
    change_ex_style(window, WS_EX_LAYERED.0, 0)?;
    let alpha = (u32::from(percent.min(100)) * 255 + 50) / 100;
    // SAFETY: plain window call; a bad handle returns an error.
    unsafe { SetLayeredWindowAttributes(hwnd(window), COLORREF(0), alpha as u8, LWA_ALPHA) }?;
    Ok(())
}

/// Whether the window is kept above ordinary ones.
pub(crate) fn is_topmost(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    let style = unsafe { GetWindowLongPtrW(hwnd(window), GWL_EXSTYLE) };
    style & WS_EX_TOPMOST.0 as isize != 0
}

/// Keeps the window above ordinary ones, or stops doing so.
///
/// `SetWindowPos` can report success and leave the window where it was while other windows
/// change their order at the same time. The same call again can go on failing for good, so each
/// new try starts from the other layer.
pub fn set_topmost(window: isize, topmost: bool) -> Result<(), StyleError> {
    let (order, other) = if topmost {
        (HWND_TOPMOST, HWND_NOTOPMOST)
    } else {
        (HWND_NOTOPMOST, HWND_TOPMOST)
    };
    let place = |order| {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        // SAFETY: plain window call; a bad handle returns an error.
        unsafe { SetWindowPos(hwnd(window), Some(order), 0, 0, 0, 0, flags) }
    };
    place(order)?;
    for _ in 1..TOPMOST_TRIES {
        if is_topmost(window) == topmost {
            return Ok(());
        }
        place(other)?;
        place(order)?;
    }
    if is_topmost(window) != topmost {
        tracing::warn!(topmost, "the window did not change its layer");
    }
    Ok(())
}

pub fn window_rect(window: isize) -> Result<Rect, StyleError> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is a valid out pointer.
    unsafe { GetWindowRect(hwnd(window), &mut rect) }?;
    Ok(Rect::from_edges(rect))
}

pub fn move_window(window: isize, rect: Rect) -> Result<(), StyleError> {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE;
    // SAFETY: plain window call.
    unsafe {
        SetWindowPos(
            hwnd(window),
            None,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            flags,
        )
    }?;
    Ok(())
}

pub fn cursor_position() -> Result<Point, StyleError> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer.
    unsafe { GetCursorPos(&mut point) }?;
    Ok(Point {
        x: point.x,
        y: point.y,
    })
}

/// The monitor nearest to `point`.
pub fn monitor_at(point: Point) -> Result<Monitor, StyleError> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: MONITOR_DEFAULTTONEAREST always yields a monitor; `info` has its size set.
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.x,
                y: point.y,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        GetMonitorInfoW(monitor, &mut info).ok()?;
        let (mut dpi, mut dpi_y) = (DEFAULT_DPI, DEFAULT_DPI);
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y)?;
        Ok(Monitor {
            work: Rect::from_edges(info.rcWork),
            bounds: Rect::from_edges(info.rcMonitor),
            dpi,
        })
    }
}

#[cfg(test)]
mod tests;
