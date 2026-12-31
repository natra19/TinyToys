//! The icon of a window, of its app or of its exe, as pixels.

use std::path::Path;

use windows::Win32::Foundation::{LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HPALETTE};
use windows::Win32::Graphics::Imaging::{
    GUID_WICPixelFormat32bppRGBA, IWICBitmapSource, IWICImagingFactory, WICBitmapUseAlpha,
    WICConvertBitmapSource,
};
use windows::Win32::UI::Shell::{IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY};
use windows::Win32::UI::WindowsAndMessaging::{
    GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, HICON, ICON_BIG, ICON_SMALL, ICON_SMALL2,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_GETICON,
};
use windows::core::Interface;

use super::app::{apps_folder, shell_item};
use crate::handle::hwnd;
use crate::imaging::{ImageError, factory};
use crate::process::Icon;
use crate::shell_items::IconImage;

const TIMEOUT_MS: u32 = 100;
const SIZES: std::ops::RangeInclusive<u32> = 8..=256;
const FETCH_SIZE: u32 = 256;

/// The window's own icon, else its class's, else the AppsFolder or exe icon, at its
/// native resolution (up to 256 px, unframed) with straight alpha. Call on a worker.
pub fn icon_native(window: isize, app_id: Option<&str>, exe: Option<&Path>) -> Option<Icon> {
    // Created first: it also gives this thread a COM apartment for the shell.
    let factory = factory().ok()?;
    // Icons borrowed from a window or class belong to it and are not destroyed.
    window_icon(window)
        .or_else(|| class_icon(window))
        .and_then(|borrowed| from_icon(&factory, borrowed).ok())
        .or_else(|| app_id.and_then(|id| from_shell(&factory, id)))
        .or_else(|| crate::process::icon(exe?, FETCH_SIZE).ok()?)
}

/// The window's icon resampled once (premultiplied Lanczos-3) to `size`×`size` straight RGBA.
pub fn icon(window: isize, app_id: Option<&str>, exe: Option<&Path>, size: u32) -> Option<Icon> {
    let size = size.clamp(*SIZES.start(), *SIZES.end());
    let native = icon_native(window, app_id, exe)?;
    if native.width == size && native.height == size {
        return Some(native);
    }
    let rgba =
        tt_core::resample::resize_rgba(&native.rgba, (native.width, native.height), (size, size))?;
    Some(Icon {
        width: size,
        height: size,
        rgba,
    })
}

fn window_icon(window: isize) -> Option<HICON> {
    for kind in [ICON_BIG, ICON_SMALL2, ICON_SMALL] {
        let mut result = 0usize;
        // SAFETY: the message carries no pointers; `result` is a valid out pointer.
        let sent = unsafe {
            SendMessageTimeoutW(
                hwnd(window),
                WM_GETICON,
                WPARAM(kind as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                TIMEOUT_MS,
                Some(&mut result),
            )
        };
        // A window that does not answer is not asked again.
        if sent.0 == 0 {
            return None;
        }
        if result != 0 {
            return Some(HICON(result as *mut _));
        }
    }
    None
}

fn class_icon(window: isize) -> Option<HICON> {
    [GCLP_HICON, GCLP_HICONSM].into_iter().find_map(|index| {
        // SAFETY: any handle value may be queried.
        let value = unsafe { GetClassLongPtrW(hwnd(window), index) };
        (value != 0).then_some(HICON(value as *mut _))
    })
}

fn from_icon(factory: &IWICImagingFactory, icon: HICON) -> Result<Icon, ImageError> {
    // SAFETY: a handle that no longer is an icon makes the call fail.
    let bitmap = unsafe { factory.CreateBitmapFromHICON(icon) }?;
    pixels_native(&bitmap.cast()?)
}

/// The icon the Start menu shows for a packaged or pinned app, at native resolution up to 256 px.
fn from_shell(factory: &IWICImagingFactory, app_id: &str) -> Option<Icon> {
    let images: IShellItemImageFactory = shell_item(&apps_folder(app_id))?.cast().ok()?;
    let wanted = SIZE {
        cx: FETCH_SIZE as i32,
        cy: FETCH_SIZE as i32,
    };
    // SAFETY: the returned bitmap is ours and deleted below.
    let bitmap: HBITMAP =
        unsafe { images.GetImage(wanted, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK) }.ok()?;
    // SAFETY: the bitmap is alive during the call; WIC copies it.
    let source =
        unsafe { factory.CreateBitmapFromHBITMAP(bitmap, HPALETTE::default(), WICBitmapUseAlpha) };
    // SAFETY: this is the only owner of the bitmap.
    let _ = unsafe { DeleteObject(bitmap.into()) };
    let raw = pixels_native(&source.ok()?.cast().ok()?).ok()?;
    let clean = crate::shell_items::icons::unframe::unframed(IconImage {
        width: raw.width,
        height: raw.height,
        rgba: raw.rgba,
    });
    Some(Icon {
        width: clean.width,
        height: clean.height,
        rgba: clean.rgba,
    })
}

fn pixels_native(source: &IWICBitmapSource) -> Result<Icon, ImageError> {
    let (mut width, mut height) = (0_u32, 0_u32);
    // SAFETY: `source` is alive; output pointers are valid.
    unsafe { source.GetSize(&mut width, &mut height)? };
    if width == 0 || height == 0 {
        return Err(ImageError::Invalid);
    }
    let mut rgba = vec![0; width as usize * height as usize * 4];
    // SAFETY: every object is alive during the calls; the buffer matches stride and height.
    unsafe {
        let straight = WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, source)?;
        straight.CopyPixels(std::ptr::null(), width * 4, &mut rgba)?;
    }
    Ok(Icon {
        width,
        height,
        rgba,
    })
}
