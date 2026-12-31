//! What the pins thread reads from and does to another program's window.
//! Nothing here waits for that program.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_STYLE, GetPropW, GetWindow, GetWindowLongPtrW, GetWindowTextW,
    GetWindowThreadProcessId, HWND_NOTOPMOST, HWND_TOPMOST, IsHungAppWindow, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, RemovePropW, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SetPropW, SetWindowPos, WS_CAPTION,
};
use windows::core::{BOOL, PCWSTR, w};

use super::geometry::Shape;
use crate::handle::hwnd;
use crate::window_style::Rect;
pub(super) use crate::window_style::is_topmost;

/// Marks a window we made topmost, so that a later run can undo it.
pub(super) const PROPERTY: PCWSTR = w!("TinyToys_Pinned");
const CONFIRM_STEP: Duration = Duration::from_millis(5);

pub(super) fn pid(window: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut pid)) };
    pid
}

pub(super) fn exists(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsWindow(Some(hwnd(window))) }.as_bool()
}

pub(super) fn is_visible(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsWindowVisible(hwnd(window)) }.as_bool()
}

fn is_hung(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsHungAppWindow(hwnd(window)) }.as_bool()
}

/// The caption. For another process Windows reads it without sending a message.
pub(super) fn title(window: isize) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetWindowTextW(hwnd(window), &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub(super) fn has_mark(window: isize) -> bool {
    // SAFETY: a static name; any handle value may be queried.
    !unsafe { GetPropW(hwnd(window), PROPERTY) }.is_invalid()
}

pub(super) fn set_mark(window: isize) -> bool {
    // SAFETY: a static name; the value is a plain number, never dereferenced.
    unsafe {
        SetPropW(
            hwnd(window),
            PROPERTY,
            Some(HANDLE(std::ptr::without_provenance_mut(1))),
        )
    }
    .is_ok()
}

pub(super) fn remove_mark(window: isize) {
    // SAFETY: as above. It fails only if the window or the mark is gone already.
    let _ = unsafe { RemovePropW(hwnd(window), PROPERTY) };
}

/// Posts the z-order change to the window's thread; a hung window applies it later.
pub(super) fn request_topmost(window: isize, topmost: bool) -> bool {
    let order: HWND = if topmost {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    // SAFETY: plain window call; a bad handle returns an error.
    unsafe { SetWindowPos(hwnd(window), Some(order), 0, 0, 0, 0, flags) }.is_ok()
}

/// Waits until the windows reach the wanted state, at most `limit`. Hung and
/// vanished windows are not waited for. False if any did not get there.
pub(super) fn await_topmost(windows: &[isize], topmost: bool, limit: Duration) -> bool {
    let start = Instant::now();
    loop {
        let pending: Vec<isize> = windows
            .iter()
            .copied()
            .filter(|&w| exists(w) && is_topmost(w) != topmost)
            .collect();
        if pending.is_empty() {
            return true;
        }
        if start.elapsed() >= limit || pending.iter().all(|&w| is_hung(w)) {
            return false;
        }
        thread::sleep(CONFIRM_STEP);
    }
}

unsafe extern "system" fn collect_all(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector `top_level` passes to this enumeration.
    unsafe { (*(list.0 as *mut Vec<isize>)).push(window.0 as isize) };
    true.into()
}

fn top_level() -> Vec<isize> {
    let mut windows: Vec<isize> = Vec::new();
    let list = LPARAM(&raw mut windows as isize);
    // SAFETY: the callback only runs during this call.
    if let Err(error) = unsafe { EnumWindows(Some(collect_all), list) } {
        tracing::warn!(code = error.code().0, "could not list windows");
    }
    windows
}

/// Windows owned by `window`, directly or not, that are topmost on their own account.
/// Leaving the topmost band takes owned windows along, so these are put back.
pub(super) fn topmost_owned(window: isize) -> Vec<isize> {
    let owned = |mut current: isize| {
        // The bound only guards against a cycle.
        (0..16).any(|_| {
            // SAFETY: any handle value may be queried.
            let owner = unsafe { GetWindow(hwnd(current), GW_OWNER) };
            current = owner.map_or(0, |o| o.0 as isize);
            current == window
        })
    };
    let mut windows = top_level();
    windows.retain(|&w| is_topmost(w) && owned(w));
    windows
}

/// Every top-level window carrying the mark.
pub(super) fn marked_windows() -> Vec<isize> {
    let mut windows = top_level();
    windows.retain(|&w| has_mark(w));
    windows
}

fn attribute<T>(
    window: isize,
    id: windows::Win32::Graphics::Dwm::DWMWINDOWATTRIBUTE,
    value: &mut T,
) -> bool {
    // SAFETY: `value` is valid for writes of the size passed; DWM checks that size.
    unsafe {
        DwmGetWindowAttribute(
            hwnd(window),
            id,
            std::ptr::from_mut(value).cast(),
            size_of::<T>() as u32,
        )
    }
    .is_ok()
}

/// On another virtual desktop, or otherwise not composed.
pub(super) fn is_cloaked(window: isize) -> bool {
    let mut cloaked = 0u32;
    attribute(window, DWMWA_CLOAKED, &mut cloaked) && cloaked != 0
}

pub(super) fn is_minimised(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsIconic(hwnd(window)) }.as_bool()
}

/// The frame as drawn, its monitor, and that monitor's DPI.
pub(super) fn shape(window: isize) -> Option<(Shape, u32)> {
    let mut frame = RECT::default();
    if !attribute(window, DWMWA_EXTENDED_FRAME_BOUNDS, &mut frame) {
        return None;
    }
    let target = hwnd(window);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let (mut dpi, mut dpi_y) = (96, 96);
    // SAFETY: `info` has its size set; the out pointers are valid; the window calls
    // accept any handle value.
    let (maximised, style) = unsafe {
        let monitor = MonitorFromWindow(target, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info).ok().ok()?;
        GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y).ok()?;
        (
            IsZoomed(target).as_bool(),
            GetWindowLongPtrW(target, GWL_STYLE),
        )
    };
    let shape = Shape {
        frame: rect(frame),
        monitor: rect(info.rcMonitor),
        maximised,
        captioned: style & WS_CAPTION.0 as isize == WS_CAPTION.0 as isize,
    };
    Some((shape, dpi))
}

fn rect(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    }
}
