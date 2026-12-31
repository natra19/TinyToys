//! The editor's text, rasterised with GDI: Segoe UI Semibold, grayscale anti-aliasing.
//!
//! Combining marks are shaped by GDI. Characters the font lacks come from Windows' font
//! linking where it has one; emoji come out as one-colour outlines, never in colour.

use std::ffi::c_void;

use tt_core::capture::document::{TextMask, TextRaster};
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, ExtTextOutW, FW_SEMIBOLD, GdiFlush, GetTextExtentPoint32W, GetTextMetricsW, HDC,
    HGDIOBJ, OUT_TT_PRECIS, SelectObject, SetBkMode, SetTextColor, TEXTMETRICW, TRANSPARENT,
};
use windows::core::w;

/// Largest em height asked of GDI.
const MAX_PX: u32 = 1000;
/// Largest mask, in pixels: 64 MB while it is drawn.
const MAX_AREA: u64 = 16 << 20;

#[derive(Clone, Copy, Debug, Default)]
pub struct GdiText;

impl TextRaster for GdiText {
    fn rasterise(&mut self, text: &str, px: u32) -> Option<TextMask> {
        render(text, px.clamp(1, MAX_PX))
    }
}

/// A memory DC, deleted on drop.
struct Dc(HDC);

impl Drop for Dc {
    fn drop(&mut self) {
        // SAFETY: created by this value's maker. Nothing to do on failure.
        let _ = unsafe { DeleteDC(self.0) };
    }
}

/// A GDI object selected into a DC; deselected and deleted on drop.
struct Selected<'a> {
    dc: &'a Dc,
    object: HGDIOBJ,
    previous: HGDIOBJ,
}

impl<'a> Selected<'a> {
    fn new(dc: &'a Dc, object: HGDIOBJ) -> Option<Self> {
        if object.is_invalid() {
            return None;
        }
        // SAFETY: both handles are live.
        let previous = unsafe { SelectObject(dc.0, object) };
        if previous.is_invalid() {
            // SAFETY: not selected, and owned here.
            let _ = unsafe { DeleteObject(object) };
            return None;
        }
        Some(Self {
            dc,
            object,
            previous,
        })
    }
}

impl Drop for Selected<'_> {
    fn drop(&mut self) {
        // SAFETY: the DC is alive (borrowed); the object is deselected before it is deleted.
        unsafe {
            SelectObject(self.dc.0, self.previous);
            let _ = DeleteObject(self.object);
        }
    }
}

fn font(dc: &Dc, px: u32) -> Option<Selected<'_>> {
    // SAFETY: the face name is a static NUL-terminated string. A negative height is the em
    // height.
    let font = unsafe {
        CreateFontW(
            -i32::try_from(px).ok()?,
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_TT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI Semibold"),
        )
    };
    Selected::new(dc, font.into())
}

fn line_width(dc: &Dc, line: &[u16]) -> Option<u32> {
    if line.is_empty() {
        return Some(0);
    }
    let mut size = SIZE::default();
    // SAFETY: the DC is live and `size` is a valid place.
    unsafe { GetTextExtentPoint32W(dc.0, line, &mut size) }
        .as_bool()
        .then(|| u32::try_from(size.cx).unwrap_or(0))
}

fn render(text: &str, px: u32) -> Option<TextMask> {
    let lines: Vec<Vec<u16>> = text
        .split('\n')
        .map(|line| {
            line.trim_end_matches('\r')
                .replace('\t', "    ")
                .encode_utf16()
                .collect()
        })
        .collect();
    if lines.iter().all(Vec::is_empty) {
        return TextMask::new(0, 0, Vec::new());
    }
    // SAFETY: a memory DC compatible with the screen, owned by `Dc`.
    let dc = Dc(unsafe { CreateCompatibleDC(None) });
    if dc.0.is_invalid() {
        return None;
    }
    let _font = font(&dc, px)?;
    let mut metrics = TEXTMETRICW::default();
    // SAFETY: the DC is live and `metrics` is a valid place.
    if !unsafe { GetTextMetricsW(dc.0, &mut metrics) }.as_bool() {
        return None;
    }
    let line_height = u32::try_from(metrics.tmHeight).ok()?;
    let mut widest = 0;
    for line in &lines {
        widest = widest.max(line_width(&dc, line)?);
    }
    // Room for glyphs that reach past their advance, the same on both sides.
    let pad = px.div_ceil(8);
    let width = widest.checked_add(2 * pad)?;
    let height = line_height.checked_mul(u32::try_from(lines.len()).ok()?)?;
    if u64::from(width) * u64::from(height) > MAX_AREA {
        return None;
    }
    draw(&dc, &lines, (width, height), (pad, line_height))
}

/// White text on black into a bitmap; the green channel is then the coverage.
fn draw(
    dc: &Dc,
    lines: &[Vec<u16>],
    (width, height): (u32, u32),
    (pad, line_height): (u32, u32),
) -> Option<TextMask> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: i32::try_from(width).ok()?,
            // Top-down.
            biHeight: -i32::try_from(height).ok()?,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a 32-bit DIB and `bits` receives its memory, which starts zeroed.
    let bitmap =
        unsafe { CreateDIBSection(Some(dc.0), &info, DIB_RGB_COLORS, &mut bits, None, 0) }.ok()?;
    let _bitmap = Selected::new(dc, bitmap.into())?;
    // SAFETY: the DC is live.
    unsafe {
        SetBkMode(dc.0, TRANSPARENT);
        SetTextColor(dc.0, COLORREF(0x00FF_FFFF));
    }
    for (index, line) in lines.iter().enumerate() {
        let top = i32::try_from(index).ok()?.checked_mul(line_height as i32)?;
        let length = u32::try_from(line.len()).ok()?;
        // SAFETY: `line` holds `length` units and outlives the call; no rectangle or spacing.
        let drawn = unsafe {
            ExtTextOutW(
                dc.0,
                pad as i32,
                top,
                Default::default(),
                None,
                windows::core::PCWSTR(line.as_ptr()),
                length,
                None,
            )
        };
        if length > 0 && !drawn.as_bool() {
            return None;
        }
    }
    // SAFETY: no preconditions; makes the drawing visible in `bits`.
    let _ = unsafe { GdiFlush() };
    if bits.is_null() {
        return None;
    }
    let length = width as usize * height as usize * 4;
    // SAFETY: the section is `length` bytes, alive until `_bitmap` drops, and GDI is done.
    let pixels = unsafe { std::slice::from_raw_parts(bits.cast::<u8>(), length) };
    TextMask::new(
        width,
        height,
        pixels.as_chunks::<4>().0.iter().map(|p| p[1]).collect(),
    )
}

#[cfg(test)]
mod tests;
