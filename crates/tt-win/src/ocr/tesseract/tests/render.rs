//! Text drawn by GDI into memory, without any window, as the samples of the real engine.

use std::ffi::c_void;

use tt_core::capture::Picture;
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, ExtTextOutW, FW_NORMAL, GdiFlush, GetTextExtentPoint32W, OUT_TT_PRECIS,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::core::{HSTRING, PCWSTR};

/// One line of text at a place.
pub struct Placed<'a> {
    pub text: &'a str,
    pub left: i32,
    pub top: i32,
}

#[derive(Clone, Copy)]
pub struct Style {
    pub face: &'static str,
    /// Em height in pixels.
    pub px: i32,
    pub dark: bool,
}

/// Grey-black on white, or light grey on near black, with ClearType as screens show it.
pub fn render(lines: &[Placed], style: Style, width: u32, height: u32) -> Picture {
    let (ink, paper): (u8, u8) = if style.dark { (220, 30) } else { (25, 255) };
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let length = width as usize * height as usize * 4;
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: a memory DC, a 32-bit DIB of `length` bytes and a font, all made, used and
    // deleted here; `bits` is read only while the bitmap lives, after `GdiFlush`.
    let bgra = unsafe {
        let dc = CreateCompatibleDC(None);
        let bitmap =
            CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0).expect("bitmap");
        std::slice::from_raw_parts_mut(bits.cast::<u8>(), length).fill(paper);
        let font = CreateFontW(
            -style.px,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            0,
            &HSTRING::from(style.face),
        );
        let old_bitmap = SelectObject(dc, bitmap.into());
        let old_font = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(u32::from(ink) * 0x01_0101));
        for line in lines {
            let units: Vec<u16> = line.text.encode_utf16().collect();
            let mut size = SIZE::default();
            assert!(GetTextExtentPoint32W(dc, &units, &mut size).as_bool());
            assert!(
                line.left + size.cx <= width as i32 && line.top + size.cy <= height as i32,
                "the line does not fit"
            );
            let drawn = ExtTextOutW(
                dc,
                line.left,
                line.top,
                Default::default(),
                None,
                PCWSTR(units.as_ptr()),
                units.len() as u32,
                None,
            );
            assert!(drawn.as_bool());
        }
        let _ = GdiFlush();
        let mut bgra = std::slice::from_raw_parts(bits.cast::<u8>(), length).to_vec();
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel[3] = 255;
        }
        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        bgra
    };
    Picture::new(width, height, bgra).expect("size")
}
