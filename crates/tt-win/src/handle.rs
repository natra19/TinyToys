//! Small RAII and conversion pieces shared by the other modules.

use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND};

/// A kernel handle closed on drop.
#[derive(Debug)]
pub(crate) struct OwnedHandle(pub(crate) HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        // SAFETY: this value is the only owner of the handle. Nothing to do on failure.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// NUL-terminated UTF-16.
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub(crate) fn hwnd(value: isize) -> HWND {
    HWND(value as *mut core::ffi::c_void)
}
