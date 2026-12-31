//! A two-colour window of this thread, put directly behind another window, to see whether that
//! one lets it through.

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, PAINTSTRUCT, UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, RegisterClassW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetWindowPos, WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::w;

use crate::handle::hwnd;
use crate::window_style::Rect;

// 0x00BBGGRR
const LEFT: COLORREF = COLORREF(0x0000_00E0);
const RIGHT: COLORREF = COLORREF(0x00E0_0000);

fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    let mut area = RECT::default();
    // SAFETY: valid out pointers, a paint that is ended and brushes that are deleted.
    unsafe {
        let dc = BeginPaint(window, &mut paint);
        if GetClientRect(window, &mut area).is_ok() {
            let middle = area.right / 2;
            let halves = [
                (
                    LEFT,
                    RECT {
                        right: middle,
                        ..area
                    },
                ),
                (
                    RIGHT,
                    RECT {
                        left: middle,
                        ..area
                    },
                ),
            ];
            for (color, half) in halves {
                let brush = CreateSolidBrush(color);
                FillRect(dc, &half, brush);
                let _ = DeleteObject(brush.into());
            }
        }
        let _ = EndPaint(window, &paint);
    }
}

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_PAINT {
        paint(window);
        return LRESULT(0);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Red on the left, blue on the right, never activated. The thread that opened it has to
/// dispatch its messages (`pump_until`) for later repaints.
pub struct PatternWindow(isize);

impl PatternWindow {
    /// Covers `area` (physical pixels), just below the window `above`.
    pub fn open_behind(above: isize, area: Rect) -> windows::core::Result<Self> {
        // SAFETY: static class name and procedure; registering twice fails harmlessly.
        let window = unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: w!("TinyToys_Pattern"),
                ..Default::default()
            });
            CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST,
                w!("TinyToys_Pattern"),
                None,
                WS_POPUP,
                area.x,
                area.y,
                area.width,
                area.height,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        let this = Self(window.0 as isize);
        // SAFETY: plain window calls on our window; a bad `above` returns an error.
        unsafe {
            SetWindowPos(
                window,
                Some(hwnd(above)),
                area.x,
                area.y,
                area.width,
                area.height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )?;
            let _ = UpdateWindow(window);
        }
        Ok(this)
    }
}

impl Drop for PatternWindow {
    fn drop(&mut self) {
        // SAFETY: created on this thread (the value stays with the test that made it).
        let _ = unsafe { DestroyWindow(hwnd(self.0)) };
    }
}
