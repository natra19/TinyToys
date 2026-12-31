//! The border: a click-through solid frame cut from a plain window.

use windows::Win32::Foundation::{
    COLORREF, ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateSolidBrush, DeleteObject, FillRect, HDC, InvalidateRect,
    RGN_DIFF, RGN_ERROR, SetWindowRgn,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GW_HWNDPREV, GWLP_USERDATA, GetClientRect,
    GetWindow, GetWindowLongPtrW, HWND_TOPMOST, LWA_ALPHA, RegisterClassW, SET_WINDOW_POS_FLAGS,
    SW_HIDE, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetWindowLongPtrW, SetWindowPos, ShowWindow, WM_CLOSE, WM_ERASEBKGND, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use super::geometry::hole;
use crate::handle::hwnd;
use crate::window_style::Rect;

pub(super) const CLASS_NAME: PCWSTR = w!("TinyToys_PinBorder");

fn colorref((r, g, b): (u8, u8, u8)) -> u32 {
    u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // A close request sent to every top-level window must not take the border away.
    if message == WM_CLOSE {
        return LRESULT(0);
    }
    if message == WM_ERASEBKGND {
        let mut area = RECT::default();
        // SAFETY: for WM_ERASEBKGND, wParam is a device context of this window;
        // the brush is deleted after use. Nothing here can panic.
        unsafe {
            let color = GetWindowLongPtrW(window, GWLP_USERDATA) as u32;
            if GetClientRect(window, &mut area).is_ok() {
                let brush = CreateSolidBrush(COLORREF(color));
                FillRect(HDC(w.0 as *mut _), &area, brush);
                let _ = DeleteObject(brush.into());
            }
        }
        return LRESULT(1);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

pub(super) fn register_class() -> windows::core::Result<()> {
    // SAFETY: asks for this executable's module; no preconditions.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: the class struct is complete and its strings are static.
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = windows::core::Error::from_thread();
        if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            return Err(error);
        }
    }
    Ok(())
}

/// A border window of the calling thread, destroyed on drop.
pub(super) struct Border {
    window: HWND,
    /// Size and thickness the region was cut for.
    cut: (i32, i32, i32),
    color: u32,
    shown: bool,
}

impl Border {
    pub(super) fn new() -> windows::core::Result<Self> {
        let style =
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
        // SAFETY: the class is registered; no parameters are retained.
        let window = unsafe {
            let instance = GetModuleHandleW(None)?.into();
            CreateWindowExW(
                style,
                CLASS_NAME,
                None,
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        let border = Self {
            window,
            cut: (0, 0, 0),
            color: 0,
            shown: false,
        };
        // SAFETY: our own layered window; it stays invisible without this call.
        unsafe { SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA) }?;
        Ok(border)
    }

    pub(super) fn hide(&mut self) {
        if std::mem::replace(&mut self.shown, false) {
            // SAFETY: our own window.
            let _ = unsafe { ShowWindow(self.window, SW_HIDE) };
        }
    }

    /// Shows the frame at `area` just above `target` in the stacking order.
    pub(super) fn show(&mut self, area: Rect, thickness: i32, color: (u8, u8, u8), target: isize) {
        let cut = (area.width, area.height, thickness);
        if cut != self.cut {
            if !self.cut_region(area, thickness) {
                // Without its hole the window would cover the target.
                tracing::warn!("could not cut a border");
                self.hide();
                return;
            }
            self.cut = cut;
        }
        let color = colorref(color);
        if color != self.color {
            self.color = color;
            // SAFETY: our own window.
            unsafe {
                SetWindowLongPtrW(self.window, GWLP_USERDATA, color as isize);
                let _ = InvalidateRect(Some(self.window), None, true);
            }
        }
        // SAFETY: any handle value may be queried.
        let above = unsafe { GetWindow(hwnd(target), GW_HWNDPREV) }.ok();
        let mut flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // Already in place: moving it again would only cause another reorder.
        if above == Some(self.window) {
            flags |= SWP_NOZORDER;
        }
        self.put(above.unwrap_or(HWND_TOPMOST), area, flags);
    }

    /// Moves and shows the window after `after`, or at the top if that fails.
    pub(super) fn put(&mut self, after: HWND, area: Rect, flags: SET_WINDOW_POS_FLAGS) {
        let place = |after, flags| {
            let (x, y, w, h) = (area.x, area.y, area.width, area.height);
            // SAFETY: moves our own window; `after` is only a position in the order.
            unsafe { SetWindowPos(self.window, Some(after), x, y, w, h, flags) }
        };
        // The window above may be gone by now, or not allowed as a position.
        let placed =
            place(after, flags).or_else(|_| place(HWND_TOPMOST, SWP_NOACTIVATE | SWP_SHOWWINDOW));
        match placed {
            Ok(()) => self.shown = true,
            Err(error) => tracing::warn!(code = error.code().0, "could not place a border"),
        }
    }

    #[cfg(feature = "test-support")]
    pub(super) fn id(&self) -> isize {
        self.window.0 as isize
    }

    fn cut_region(&self, area: Rect, thickness: i32) -> bool {
        let inner = hole(area.width, area.height, thickness);
        // SAFETY: the regions are ours; the system takes `outer` over when
        // SetWindowRgn succeeds, everything else is deleted here.
        unsafe {
            let outer = CreateRectRgn(0, 0, area.width, area.height);
            let cut = CreateRectRgn(
                inner.x,
                inner.y,
                inner.x + inner.width,
                inner.y + inner.height,
            );
            // Fails too if either region could not be created.
            let combined = CombineRgn(Some(outer), Some(outer), Some(cut), RGN_DIFF) != RGN_ERROR;
            let _ = DeleteObject(cut.into());
            let set = combined && SetWindowRgn(self.window, Some(outer), true) != 0;
            if !set {
                let _ = DeleteObject(outer.into());
            }
            set
        }
    }
}

impl Drop for Border {
    fn drop(&mut self) {
        // SAFETY: created on this thread (the type is not Send).
        if let Err(error) = unsafe { DestroyWindow(self.window) } {
            tracing::warn!(code = error.code().0, "could not destroy a border");
        }
    }
}
