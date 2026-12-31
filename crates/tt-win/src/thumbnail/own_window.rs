//! What DWM does for a window of this process that a switcher needs: keeping it unpainted,
//! rounding its corners and fading it as a whole.

use windows::Win32::Foundation::{COLORREF, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAK, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetCursorPos, GetWindowLongPtrW, LWA_ALPHA, PostMessageW,
    SetLayeredWindowAttributes, SetWindowLongPtrW, WM_MOUSEMOVE, WS_EX_LAYERED,
};
use windows::core::BOOL;

use super::ThumbnailError;
use crate::handle::hwnd;

/// A cloaked window takes the focus and draws, but is not seen.
pub fn set_cloaked(window: isize, cloaked: bool) -> Result<(), ThumbnailError> {
    let value = BOOL::from(cloaked);
    // SAFETY: the value is passed with its size; a foreign or stale handle fails.
    unsafe {
        DwmSetWindowAttribute(
            hwnd(window),
            DWMWA_CLOAK,
            (&raw const value).cast(),
            size_of_val(&value) as u32,
        )
    }?;
    Ok(())
}

/// The corners Windows 11 gives ordinary windows; a borderless one has to ask.
pub fn round_corners(window: isize) -> Result<(), ThumbnailError> {
    let corner = DWMWCP_ROUND;
    // SAFETY: the value is passed with its size.
    unsafe {
        DwmSetWindowAttribute(
            hwnd(window),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corner).cast(),
            size_of_val(&corner) as u32,
        )
    }?;
    Ok(())
}

/// How opaque the whole window is. Below 255 it is a layered window, and at 255 an ordinary one
/// again: DWM draws no Acrylic behind a layered window. Paint it after going back to 255.
pub fn set_alpha(window: isize, alpha: u8) -> Result<(), ThumbnailError> {
    let target = hwnd(window);
    let layered = WS_EX_LAYERED.0 as isize;
    // SAFETY: style and attribute calls on a window; a bad handle fails below.
    unsafe {
        let style = GetWindowLongPtrW(target, GWL_EXSTYLE);
        if alpha == u8::MAX {
            if style & layered != 0 {
                SetWindowLongPtrW(target, GWL_EXSTYLE, style & !layered);
            }
            return Ok(());
        }
        if style & layered == 0 {
            SetWindowLongPtrW(target, GWL_EXSTYLE, style | layered);
        }
        SetLayeredWindowAttributes(target, COLORREF(0), alpha, LWA_ALPHA)?;
    }
    Ok(())
}

/// Sends a window of this process a `WM_MOUSEMOVE` for where the pointer rests, if that is
/// inside it. Windows may send none to a window that is uncloaked under a resting pointer,
/// and a button message alone does not tell the toolkit where the click is.
pub fn announce_pointer(window: isize) -> Result<(), ThumbnailError> {
    let target = hwnd(window);
    let (mut point, mut client) = (POINT::default(), RECT::default());
    // SAFETY: both are written during these calls; a bad handle fails.
    unsafe {
        GetCursorPos(&mut point)?;
        GetClientRect(target, &mut client)?;
        ScreenToClient(target, &mut point).ok()?;
    }
    if let Some(at) = mouse_position(point, client) {
        // SAFETY: a message without pointers.
        unsafe { PostMessageW(Some(target), WM_MOUSEMOVE, WPARAM(0), at) }?;
    }
    Ok(())
}

/// The `lParam` of a mouse message at `point`, `None` outside the client area. A secondary
/// monitor gives negative screen coordinates, but inside a window they are never negative.
pub(super) fn mouse_position(point: POINT, client: RECT) -> Option<LPARAM> {
    let inside = (client.left..client.right).contains(&point.x)
        && (client.top..client.bottom).contains(&point.y);
    // two 16-bit halves: x low, y high
    let packed = (point.y << 16) | (point.x & 0xFFFF);
    inside.then_some(LPARAM(packed as isize))
}
