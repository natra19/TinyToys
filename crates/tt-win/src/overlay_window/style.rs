//! The overlay's window styles, kept against whoever rewrites them.
//!
//! winit writes the whole extended style from its own flags on hide, show and level changes,
//! which would let the next click hit the overlay. A subclass corrects each write.

use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    DwmSetWindowAttribute,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetWindowThreadProcessId, LWA_ALPHA, STYLESTRUCT, SWP_NOACTIVATE, SWP_NOSIZE,
    SWP_NOZORDER, SetLayeredWindowAttributes, SetWindowLongPtrW, SetWindowPos, WM_NCDESTROY,
    WM_STYLECHANGING, WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TRANSPARENT,
};
use windows::core::{BOOL, Error};

use crate::handle::hwnd;
use crate::window_style::{Point, StyleError, set_topmost};

const SUBCLASS_ID: usize = 0x5454_4f56;
const KEPT: u32 = WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;

/// Opacity in percent as the window's alpha.
pub fn alpha(percent: u8) -> u8 {
    let percent = u32::from(percent.min(100));
    u8::try_from((percent * 255 + 50) / 100).unwrap_or(u8::MAX)
}

unsafe extern "system" fn keep(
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
        style.styleNew = (style.styleNew | KEPT) & !WS_EX_APPWINDOW.0;
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself from the window that is going away.
        let _ = unsafe { RemoveWindowSubclass(window, Some(keep), SUBCLASS_ID) };
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// A window turned into an overlay. Dropping it stops keeping the styles; the window itself
/// is the caller's. Not `Send`: it belongs to the window's thread.
pub struct OverlayStyle {
    window: isize,
    _thread: PhantomData<*const ()>,
}

impl OverlayStyle {
    /// Click-through, never activated, no taskbar or Alt+Tab entry, topmost, `percent` opaque,
    /// corners rounded where Windows can. `window` must belong to this thread.
    pub fn apply(window: isize, percent: u8) -> Result<Self, StyleError> {
        let target = hwnd(window);
        // SAFETY: any handle value may be queried.
        let owner = unsafe { GetWindowThreadProcessId(target, None) };
        // SAFETY: no preconditions.
        if owner != unsafe { GetCurrentThreadId() } {
            return Err(Error::from(windows::Win32::Foundation::E_INVALIDARG).into());
        }
        // SAFETY: a window of this thread; the procedure is static and removed by `drop`.
        if !unsafe { SetWindowSubclass(target, Some(keep), SUBCLASS_ID, 0) }.as_bool() {
            return Err(Error::from(windows::Win32::Foundation::E_FAIL).into());
        }
        let style = Self {
            window,
            _thread: PhantomData,
        };
        // SAFETY: the subclass above adds the styles to whatever is written here.
        unsafe {
            let old =
                windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(target, GWL_EXSTYLE);
            SetWindowLongPtrW(target, GWL_EXSTYLE, old | KEPT as isize);
        }
        // a layered window is invisible until this is called
        style.set_opacity(percent)?;
        style.look();
        style.raise()?;
        Ok(style)
    }

    /// Cosmetic, and refused by older Windows: the panel is then square.
    fn look(&self) {
        let corner = DWMWCP_ROUND;
        let no_animation = BOOL::from(true);
        // SAFETY: both values are read during the call, with their own sizes.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd(self.window),
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const corner).cast(),
                size_of_val(&corner) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd(self.window),
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const no_animation).cast(),
                size_of::<BOOL>() as u32,
            );
        }
    }

    pub fn set_opacity(&self, percent: u8) -> Result<(), StyleError> {
        let (window, alpha) = (hwnd(self.window), alpha(percent));
        // SAFETY: plain window call; a bad handle returns an error.
        unsafe { SetLayeredWindowAttributes(window, COLORREF(0), alpha, LWA_ALPHA) }?;
        Ok(())
    }

    /// Moves the top left corner, in physical pixels, without activating.
    pub fn place(&self, at: Point) -> Result<(), StyleError> {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        // SAFETY: plain window call; a bad handle returns an error.
        unsafe { SetWindowPos(hwnd(self.window), None, at.x, at.y, 0, 0, flags) }?;
        Ok(())
    }

    /// Back above the other topmost windows, without activating.
    pub fn raise(&self) -> Result<(), StyleError> {
        set_topmost(self.window, true)
    }
}

impl Drop for OverlayStyle {
    fn drop(&mut self) {
        // SAFETY: installed by this thread. It fails harmlessly if the window is gone.
        let _ = unsafe { RemoveWindowSubclass(hwnd(self.window), Some(keep), SUBCLASS_ID) };
    }
}

#[cfg(test)]
mod tests;
