//! The colours and fonts of what is drawn over the picture.

use std::collections::HashMap;

use tt_core::Rgb;
use tt_core::capture::geometry::scale_px;
use windows::Win32::Foundation::{COLORREF, SIZE};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DeleteObject,
    FW_NORMAL, FW_SEMIBOLD, GetTextExtentPoint32W, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
    SelectObject,
};
use windows::core::w;

use super::Appearance;
use super::scene::Ink;
use crate::system_colors::{self, ContrastColors};

const WHITE: Rgb = Rgb(255, 255, 255);
const BLACK: Rgb = Rgb(0x11, 0x11, 0x11);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Theme {
    mid: Rgb,
    inner: Rgb,
    pub(super) light: Rgb,
    pub(super) dark: Rgb,
    pub(super) handle: Rgb,
    pub(super) handle_edge: Rgb,
    pub(super) surface: Rgb,
    pub(super) text: Rgb,
    pub(super) border: Rgb,
    pub(super) border_width: u32,
}

impl Theme {
    pub(super) fn new(appearance: Appearance, contrast: Option<ContrastColors>) -> Self {
        let rgb = |c: system_colors::Rgb| Rgb(c.r, c.g, c.b);
        if let Some(c) = contrast {
            let (window, text, highlight) = (rgb(c.window), rgb(c.text), rgb(c.highlight));
            return Self {
                mid: highlight,
                inner: window,
                light: highlight,
                dark: window,
                handle: window,
                handle_edge: text,
                surface: window,
                text,
                border: text,
                border_width: 2,
            };
        }
        let (mid, surface, text, border) = match appearance {
            Appearance::Light => (
                Rgb(0x93, 0x5C, 0x35),
                WHITE,
                Rgb(0x22, 0x26, 0x2E),
                Rgb(0x7E, 0x87, 0x94),
            ),
            Appearance::Dark => (
                Rgb(0xD9, 0xA7, 0x80),
                Rgb(0x2B, 0x2F, 0x37),
                Rgb(0xEC, 0xEE, 0xF2),
                Rgb(0x89, 0x91, 0x9E),
            ),
        };
        Self {
            mid,
            inner: WHITE,
            light: WHITE,
            dark: BLACK,
            handle: WHITE,
            handle_edge: BLACK,
            surface,
            text,
            border,
            border_width: 1,
        }
    }

    /// The theme in force now.
    pub(super) fn current(appearance: Appearance) -> Self {
        let contrast = system_colors::high_contrast()
            .unwrap_or(false)
            .then(system_colors::contrast_colors);
        Self::new(appearance, contrast)
    }

    pub(super) fn ink(&self, ink: Ink) -> Rgb {
        match ink {
            Ink::Mid => self.mid,
            Ink::Inner => self.inner,
            Ink::Light => self.light,
            Ink::Dark => self.dark,
        }
    }
}

pub(super) fn colorref(c: Rgb) -> COLORREF {
    COLORREF(u32::from(c.0) | u32::from(c.1) << 8 | u32::from(c.2) << 16)
}

/// A GDI object deleted on drop.
pub(super) struct Object(pub(super) HGDIOBJ);

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: created by the owner and no longer selected into a DC.
        let _ = unsafe { DeleteObject(self.0) };
    }
}

/// Segoe UI in the sizes used so far, keyed by scale and weight.
#[derive(Default)]
pub(super) struct Fonts(HashMap<(u32, bool), Object>);

impl Fonts {
    pub(super) fn get(&mut self, percent: u32, bold: bool) -> HFONT {
        let font = self.0.entry((percent, bold)).or_insert_with(|| {
            let weight = if bold { FW_SEMIBOLD } else { FW_NORMAL };
            // SAFETY: the face name is static; the font is deleted by `Object`.
            let font = unsafe {
                CreateFontW(
                    -(scale_px(12, percent) as i32),
                    0,
                    0,
                    0,
                    weight.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    0,
                    w!("Segoe UI"),
                )
            };
            Object(font.into())
        });
        HFONT(font.0.0)
    }

    /// The width of a chip label; `dc` only lends its font.
    pub(super) fn width(&mut self, dc: HDC, text: &str, percent: u32) -> u32 {
        let units: Vec<u16> = text.encode_utf16().collect();
        let font = self.get(percent, true);
        let mut size = SIZE::default();
        // SAFETY: the font is alive and selected out again; `size` is a valid out pointer.
        unsafe {
            let previous = SelectObject(dc, font.into());
            let _ = GetTextExtentPoint32W(dc, &units, &mut size);
            SelectObject(dc, previous);
        }
        size.cx.max(0) as u32
    }
}
