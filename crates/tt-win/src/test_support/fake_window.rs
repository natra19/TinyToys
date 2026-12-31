//! The window of `tt-fake-process --window`: an ordinary app window that answers only while
//! its owner pumps, so that a test controls when it is "not responding".

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, RegisterClassW,
    TranslateMessage, WNDCLASSW, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::w;

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Lives until its process ends.
pub struct FakeWindow(());

impl FakeWindow {
    /// Visible, titled `TinyToys fake window`, at (100, 100), 320 x 200.
    pub fn open() -> windows::core::Result<Self> {
        let class = w!("TinyToys_FakeApp");
        // SAFETY: static class name, title and procedure.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            });
            CreateWindowExW(
                Default::default(),
                class,
                w!("TinyToys fake window"),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                100,
                100,
                320,
                200,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        Ok(Self(()))
    }

    /// Answers messages until the process ends. Call it on the thread that opened the window.
    pub fn pump(self) {
        let mut message = MSG::default();
        // SAFETY: a valid message out pointer; messages of this thread only.
        unsafe {
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}
