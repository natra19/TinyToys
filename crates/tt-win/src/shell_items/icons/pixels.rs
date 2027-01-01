//! A shell bitmap to straight-alpha RGBA.
//!
//! `IShellItemImageFactory` does not document whether its alpha is premultiplied, so the
//! pixels decide: a premultiplied image never has a colour above its alpha. On Windows 11
//! the icons of notepad.exe and of a folder came out straight.

use windows::Win32::Foundation::E_FAIL;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW, HBITMAP,
};

use super::IconImage;

/// Far above the largest size asked for.
const MAX_SIDE: i32 = 1024;

/// Deletes the bitmap when dropped.
struct OwnedBitmap(HBITMAP);

impl Drop for OwnedBitmap {
    fn drop(&mut self) {
        // SAFETY: this value is the only owner. Nothing to do on failure.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Reads and deletes `bitmap`.
pub(in crate::shell_items) fn take(bitmap: HBITMAP) -> windows::core::Result<IconImage> {
    let (width, height, mut bgra) = take_bgra(bitmap)?;
    to_straight_rgba(&mut bgra);
    Ok(IconImage {
        width,
        height,
        rgba: bgra,
    })
}

/// Width, height and top-down BGRA as the shell stored it. Deletes `bitmap`.
pub(super) fn take_bgra(bitmap: HBITMAP) -> windows::core::Result<(u32, u32, Vec<u8>)> {
    let bitmap = OwnedBitmap(bitmap);
    let mut shape = BITMAP::default();
    let size = size_of::<BITMAP>() as i32;
    // SAFETY: the buffer is a BITMAP and its size is passed.
    let read = unsafe { GetObjectW(bitmap.0.into(), size, Some((&raw mut shape).cast())) };
    let (width, height) = (shape.bmWidth, shape.bmHeight.abs());
    if read == 0 || !(1..=MAX_SIDE).contains(&width) || !(1..=MAX_SIDE).contains(&height) {
        return Err(E_FAIL.into());
    }
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            // negative: rows from the top
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bgra = vec![0u8; width as usize * height as usize * 4];
    // SAFETY: the buffer holds `height` rows of `width` 32-bit pixels, which is what `info`
    // asks for; the device context is deleted before returning.
    let lines = unsafe {
        let context = CreateCompatibleDC(None);
        let lines = GetDIBits(
            context,
            bitmap.0,
            0,
            height as u32,
            Some(bgra.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(context);
        lines
    };
    if lines != height {
        return Err(E_FAIL.into());
    }
    Ok((width as u32, height as u32, bgra))
}

/// Swaps to RGBA, gives an image without any alpha full alpha, and undoes premultiplication.
pub(super) fn to_straight_rgba(pixels: &mut [u8]) {
    let (pixels, _) = pixels.as_chunks_mut::<4>();
    let no_alpha = pixels.iter().all(|p| p[3] == 0);
    let premultiplied = !no_alpha && is_premultiplied(pixels);
    for pixel in pixels {
        pixel.swap(0, 2);
        if no_alpha {
            pixel[3] = 255;
        } else if premultiplied {
            unpremultiply(pixel);
        }
    }
}

fn is_premultiplied(pixels: &[[u8; 4]]) -> bool {
    pixels
        .iter()
        .all(|[a, b, c, alpha]| a.max(b).max(c) <= alpha)
}

fn unpremultiply(pixel: &mut [u8; 4]) {
    let alpha = u32::from(pixel[3]);
    if alpha == 0 || alpha == 255 {
        return;
    }
    for channel in &mut pixel[..3] {
        *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
    }
}
