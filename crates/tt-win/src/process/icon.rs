//! The icon of an executable as pixels.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppRGBA, IWICBitmapSource, WICConvertBitmapSource,
};
use windows::Win32::UI::Shell::SHDefExtractIconW;
use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, HICON};
use windows::core::PCWSTR;

use crate::imaging::{ImageError, factory};

const SIZES: std::ops::RangeInclusive<u32> = 8..=256;

/// Top-down RGBA with straight (not premultiplied) alpha, as `Image::from_rgba8` takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: this value is the only owner of the icon. Nothing to do on failure.
        let _ = unsafe { DestroyIcon(self.0) };
    }
}

/// The first icon of the file at about `size` pixels (clamped to 8..=256). `Ok(None)` if the
/// file has none. Callable from any thread; it reads the file, so use a worker.
pub fn icon(path: &Path, size: u32) -> Result<Option<Icon>, ImageError> {
    let size = size.clamp(*SIZES.start(), *SIZES.end());
    // Created first: it also gives this thread a COM apartment for the shell.
    let factory = factory()?;
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut handle = HICON::default();
    // SAFETY: the path is NUL-terminated; a returned icon is owned below.
    unsafe { SHDefExtractIconW(PCWSTR(path.as_ptr()), 0, 0, Some(&mut handle), None, size) }
        .ok()?;
    if handle.is_invalid() {
        return Ok(None);
    }
    let handle = OwnedIcon(handle);
    // SAFETY: the icon is alive during the calls; the buffer matches the stride and height.
    unsafe {
        let bitmap = factory.CreateBitmapFromHICON(handle.0)?;
        let source: IWICBitmapSource =
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &bitmap)?;
        let (mut width, mut height) = (0, 0);
        source.GetSize(&mut width, &mut height)?;
        if width > *SIZES.end() || height > *SIZES.end() {
            return Err(ImageError::TooLarge);
        }
        let mut rgba = vec![0; width as usize * height as usize * 4];
        source.CopyPixels(std::ptr::null(), width * 4, &mut rgba)?;
        Ok(Some(Icon {
            width,
            height,
            rgba,
        }))
    }
}
