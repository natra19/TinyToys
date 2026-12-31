//! A picture of one window, for evidence of the test's own windows.

use std::path::Path;

use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

use crate::handle::hwnd;
use crate::imaging::{Pixels, encode_png};
use crate::window_style::window_rect;

/// `PW_RENDERFULLCONTENT`: includes content drawn by the compositor.
const FULL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

/// Saves the window as PNG without showing what covers it.
pub fn screenshot(window: isize, path: &Path) -> Result<(), String> {
    let rect = window_rect(window).map_err(|e| e.to_string())?;
    let (width, height) = (rect.width.max(1), rect.height.max(1));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let size = width as usize * height as usize * 4;
    // SAFETY: the DIB section has exactly `size` bytes and is read before it is
    // deleted; the DC and bitmap are released on every path.
    let bgra = unsafe {
        let dc = CreateCompatibleDC(None);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| {
                let _ = DeleteDC(dc);
                e.to_string()
            })?;
        let old = SelectObject(dc, bitmap.into());
        let printed = PrintWindow(hwnd(window), dc, FULL_CONTENT).as_bool();
        let mut pixels = std::slice::from_raw_parts(bits.cast::<u8>(), size).to_vec();
        SelectObject(dc, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        if !printed {
            return Err("the window could not be printed".into());
        }
        pixels
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .for_each(|p| p[3] = 255);
        pixels
    };
    let png = encode_png(&Pixels {
        width: width as u32,
        height: height as u32,
        bgra,
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(path, png).map_err(|e| e.to_string())
}

/// The colours of one row of pixels as the screen shows it, in memory only. The caller reads
/// only places that show its own content.
pub fn screen_row(x: i32, y: i32, width: i32) -> Result<Vec<(u8, u8, u8)>, String> {
    let width = width.max(1);
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -1,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: the DIB section has `width` pixels of 4 bytes and is read before it is deleted;
    // both DCs and the bitmap are released on every path.
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let mut bits = std::ptr::null_mut();
        let row = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .map_err(|e| e.to_string())
            .and_then(|bitmap| {
                let old = SelectObject(dc, bitmap.into());
                let copied = BitBlt(dc, 0, 0, width, 1, Some(screen), x, y, SRCCOPY);
                let bytes = std::slice::from_raw_parts(bits.cast::<u8>(), width as usize * 4);
                let pixels = bytes.as_chunks::<4>().0.iter();
                let row = pixels.map(|p| (p[2], p[1], p[0])).collect();
                SelectObject(dc, old);
                let _ = DeleteObject(bitmap.into());
                copied.map(|()| row).map_err(|e| e.to_string())
            });
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        row
    }
}
