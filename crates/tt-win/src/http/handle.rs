//! An owned `HINTERNET`.

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp as wh;

use super::error::HttpError;

/// Closed on drop.
pub(super) struct Handle(*mut c_void);

impl Handle {
    /// Takes ownership of what an opening call returned; null is that call's failure.
    pub(super) fn new(raw: *mut c_void) -> Result<Self, HttpError> {
        if raw.is_null() {
            Err(failure(&windows::core::Error::from_thread()))
        } else {
            Ok(Self(raw))
        }
    }

    pub(super) fn raw(&self) -> *mut c_void {
        self.0
    }

    /// Sets an option whose value WinHTTP copies.
    pub(super) fn set(&self, option: u32, value: &[u8]) -> Result<(), HttpError> {
        // SAFETY: an open handle and a buffer of the passed length.
        unsafe { wh::WinHttpSetOption(Some(self.0), option, Some(value)) }.map_err(|e| failure(&e))
    }

    pub(super) fn set_u32(&self, option: u32, value: u32) -> Result<(), HttpError> {
        self.set(option, &value.to_ne_bytes())
    }

    /// Reads an option into `out` and returns the number of bytes written.
    ///
    /// # Safety
    ///
    /// `out` must be valid for writes of `size` bytes, and any bit pattern WinHTTP writes for
    /// `option` must be a valid value of what is there.
    pub(super) unsafe fn query(
        &self,
        option: u32,
        out: *mut c_void,
        size: usize,
    ) -> Result<usize, HttpError> {
        let mut len = size as u32;
        // SAFETY: an open handle; the caller vouches for `out` and `size`.
        unsafe { wh::WinHttpQueryOption(self.0, option, Some(out), &mut len) }
            .map_err(|e| failure(&e))?;
        Ok(len as usize)
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by us and closed only here. A failure leaves nothing to do.
        let _ = unsafe { wh::WinHttpCloseHandle(self.0) };
    }
}

/// The error of a failed WinHTTP call.
pub(super) fn failure(error: &windows::core::Error) -> HttpError {
    // WinHTTP codes arrive wrapped as `HRESULT_FROM_WIN32`.
    HttpError::windows((error.code().0 as u32) & 0xFFFF, 0)
}
