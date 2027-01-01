//! The overlay's window styles, kept against whoever rewrites them.
//!
//! winit writes the whole extended style from its own flags on hide, show and level changes,
//! which would let the next click hit the overlay. A subclass corrects each write, and clears
//! the redirection bitmap to transparent black on `WM_ERASEBKGND` so per-pixel alpha never
//! flashes white.

use std::marker::PhantomData;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND, DWMWA_BORDER_COLOR, DWMWA_COLOR_DEFAULT,
    DWMWA_COLOR_NONE, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE,
    DWMWCP_DONOTROUND, DWMWCP_ROUND, DwmEnableBlurBehindWindow, DwmIsCompositionEnabled,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BLACK_BRUSH, CreateRectRgn, DeleteObject, FillRect, GetStockObject, HBRUSH, HDC,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetClientRect, GetWindowLongPtrW, GetWindowThreadProcessId, LWA_ALPHA,
    STYLESTRUCT, SWP_NOACTIVATE, SWP_NOSIZE, SWP_NOZORDER, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, WM_ERASEBKGND, WM_NCDESTROY, WM_STYLECHANGING,
    WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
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
    if message == WM_ERASEBKGND {
        let mut rect = RECT::default();
        // SAFETY: for WM_ERASEBKGND, `w` is a device context of this window. Painting with
        // BLACK_BRUSH writes 0x00000000 (transparent black) to the redirection bitmap.
        unsafe {
            if GetClientRect(window, &mut rect).is_ok() {
                FillRect(
                    HDC(w.0 as *mut _),
                    &rect,
                    HBRUSH(GetStockObject(BLACK_BRUSH).0),
                );
            }
        }
        return LRESULT(1);
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself from the window that is going away.
        let _ = unsafe { RemoveWindowSubclass(window, Some(keep), SUBCLASS_ID) };
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Asks DWM to composite the window's redirection bitmap using its per-pixel alpha channel
/// without blurring behind it (empty blur region, the same mechanism winit uses).
fn set_per_pixel_blur_behind(window: HWND, enable: bool) -> bool {
    // SAFETY: plain DWM query; no preconditions.
    let composed = unsafe { DwmIsCompositionEnabled() }.is_ok_and(BOOL::as_bool);
    if enable && !composed {
        return false;
    }
    // SAFETY: creating and immediately deleting a GDI region after passing it to DWM.
    unsafe {
        let region = CreateRectRgn(0, 0, -1, -1);
        let bb = DWM_BLURBEHIND {
            dwFlags: if enable {
                DWM_BB_ENABLE | DWM_BB_BLURREGION
            } else {
                DWM_BB_ENABLE
            },
            fEnable: BOOL::from(enable),
            hRgnBlur: region,
            fTransitionOnMaximized: BOOL::from(false),
        };
        let result = DwmEnableBlurBehindWindow(window, &bb);
        if !region.is_invalid() {
            let _ = DeleteObject(region.into());
        }
        result.is_ok()
    }
}

/// A window turned into an overlay. Dropping it stops keeping the styles; the window itself
/// is the caller's. Not `Send`: it belongs to the window's thread.
pub struct OverlayStyle {
    window: isize,
    per_pixel: bool,
    _thread: PhantomData<*const ()>,
}

impl OverlayStyle {
    /// Click-through, never activated, no taskbar or Alt+Tab entry, topmost.
    ///
    /// When `want_per_pixel` is true, enables per-pixel transparency (full window alpha 255,
    /// Slint paints translucent/transparent background and opaque digits, no DWM border or
    /// corner rounding). If DWM refuses, falls back to uniform layered `LWA_ALPHA` (`percent`)
    /// with rounded corners. `window` must belong to this thread.
    pub fn apply(window: isize, percent: u8, want_per_pixel: bool) -> Result<Self, StyleError> {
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
        let mut style = Self {
            window,
            per_pixel: false,
            _thread: PhantomData,
        };
        // SAFETY: the subclass above adds the styles to whatever is written here.
        unsafe {
            let old = GetWindowLongPtrW(target, GWL_EXSTYLE);
            SetWindowLongPtrW(target, GWL_EXSTYLE, old | KEPT as isize);
        }
        style.set_surface(want_per_pixel, percent)?;
        style.disable_transitions();
        style.raise()?;
        Ok(style)
    }

    /// True while per-pixel transparency is active on this window.
    pub fn per_pixel(&self) -> bool {
        self.per_pixel
    }

    /// Switches between per-pixel alpha (full layered alpha 255) and uniform layered alpha
    /// (`percent`). Returns whether per-pixel transparency is active after the call.
    pub fn set_surface(&mut self, want_per_pixel: bool, percent: u8) -> Result<bool, StyleError> {
        let target = hwnd(self.window);
        let per_pixel = want_per_pixel && set_per_pixel_blur_behind(target, true);
        self.per_pixel = per_pixel;
        // A layered window stays invisible until SetLayeredWindowAttributes is called.
        let window_alpha = if per_pixel { 255 } else { alpha(percent) };
        // SAFETY: plain window call; a bad handle returns an error.
        unsafe { SetLayeredWindowAttributes(target, COLORREF(0), window_alpha, LWA_ALPHA) }?;
        self.apply_frame(per_pixel);
        Ok(per_pixel)
    }

    /// Cosmetic attributes: in per-pixel mode Slint draws the rounded background itself so
    /// DWM must not draw a border or rounded frame around a transparent overlay.
    fn apply_frame(&self, per_pixel: bool) {
        let corner = if per_pixel {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        let border: u32 = if per_pixel {
            DWMWA_COLOR_NONE
        } else {
            DWMWA_COLOR_DEFAULT
        };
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
                DWMWA_BORDER_COLOR,
                (&raw const border).cast(),
                size_of_val(&border) as u32,
            );
        }
    }

    fn disable_transitions(&self) {
        let no_animation = BOOL::from(true);
        // SAFETY: value is read during the call with its own size.
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd(self.window),
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&raw const no_animation).cast(),
                size_of::<BOOL>() as u32,
            );
        }
    }

    pub fn set_opacity(&self, percent: u8) -> Result<(), StyleError> {
        let window_alpha = if self.per_pixel { 255 } else { alpha(percent) };
        // SAFETY: plain window call; a bad handle returns an error.
        unsafe {
            SetLayeredWindowAttributes(hwnd(self.window), COLORREF(0), window_alpha, LWA_ALPHA)
        }?;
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
