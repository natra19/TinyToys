//! Making another window a magnifier that floats above the overlay.

use windows::Win32::Foundation::COLORREF;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA, SWP_NOACTIVATE, SWP_NOSIZE,
    SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use crate::handle::hwnd;
use crate::window_style::{Point, StyleError, set_no_activate, set_tool_window, set_topmost};

/// Makes `loupe` a topmost tool window that never takes the focus and that the mouse
/// goes through. Apply before it is first shown if showing it would activate it.
pub fn style_loupe(loupe: isize) -> Result<(), StyleError> {
    set_tool_window(loupe)?;
    set_no_activate(loupe)?;
    let window = hwnd(loupe);
    // SAFETY: plain style calls; a bad handle fails in the calls that report it.
    unsafe {
        let style = GetWindowLongPtrW(window, GWL_EXSTYLE);
        let through = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;
        SetWindowLongPtrW(window, GWL_EXSTYLE, style | through);
        // A layered window stays invisible without this; 255 is fully opaque.
        SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA)?;
    }
    set_topmost(loupe, true)
}

/// Moves the loupe so that its top left corner is `at` and lifts it above the
/// overlays, without activating or resizing it.
pub fn place_loupe(loupe: isize, at: Point) {
    let flags = SWP_NOSIZE | SWP_NOACTIVATE;
    // SAFETY: plain window call; a bad handle returns an error.
    let placed = unsafe { SetWindowPos(hwnd(loupe), Some(HWND_TOPMOST), at.x, at.y, 0, 0, flags) };
    if let Err(error) = placed {
        tracing::warn!(code = error.code().0, "could not place the loupe");
    }
}
