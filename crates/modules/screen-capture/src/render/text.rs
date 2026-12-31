//! Text masks, kept so that a drag does not rasterise the same text again.

use std::collections::HashMap;
use std::sync::Arc;

use skrifa::instance::{LocationRef, Size};
use skrifa::outline::OutlinePen;
use skrifa::{FontRef, MetadataProvider};
use tiny_skia::{FillRule, Transform};
use tt_core::capture::document::{TextMask, TextRaster};
use tt_core::capture::{Picture, Rect};
use unicode_normalization::UnicodeNormalization;

use super::{RenderError, filters};

/// Masks kept; typing makes one per committed string.
const MAX_MASKS: usize = 256;
/// Bytes of blurred patches kept; the newest stays whatever its size.
const MAX_PATCH_BYTES: usize = 64 * 1024 * 1024;

/// A blurred area: of which pixels, what of them, and how much.
#[derive(PartialEq)]
struct PatchKey {
    /// [`Picture::revision`] of the base: an address could be taken by a later picture.
    base: u64,
    area: Rect,
    excluded: Vec<Rect>,
    sigma: u32,
}

pub(crate) struct TextCache {
    raster: Box<dyn TextRaster>,
    masks: HashMap<(String, u32), Arc<TextMask>>,
    /// Oldest first. Preview tiles ask for the same patch once each.
    patches: Vec<(PatchKey, Arc<Vec<u8>>)>,
}

impl TextCache {
    pub(crate) fn new(raster: Box<dyn TextRaster>) -> Self {
        Self {
            raster,
            masks: HashMap::new(),
            patches: Vec::new(),
        }
    }

    /// The blurred pixels of `area`, made once while the same editor or job asks for them.
    pub(super) fn blur(
        &mut self,
        base: &Picture,
        area: Rect,
        excluded: &[Rect],
        sigma: u32,
    ) -> Result<Arc<Vec<u8>>, RenderError> {
        let key = PatchKey {
            base: base.revision(),
            area,
            excluded: excluded.to_vec(),
            sigma,
        };
        if let Some((_, patch)) = self.patches.iter().find(|(k, _)| *k == key) {
            return Ok(Arc::clone(patch));
        }
        let patch = Arc::new(filters::blur(base, area, excluded, sigma)?);
        let mut held: usize = self.patches.iter().map(|(_, p)| p.len()).sum();
        while held + patch.len() > MAX_PATCH_BYTES && !self.patches.is_empty() {
            held -= self.patches.remove(0).1.len();
        }
        self.patches.push((key, Arc::clone(&patch)));
        Ok(patch)
    }

    pub(crate) fn mask(&mut self, text: &str, px: u32) -> Option<Arc<TextMask>> {
        let key = (text.to_owned(), px);
        if let Some(mask) = self.masks.get(&key) {
            return Some(Arc::clone(mask));
        }
        let mask = Arc::new(if px & (1 << 31) != 0 {
            hand(text, px & !(1 << 31))?
        } else {
            self.raster.rasterise(text, px)?
        });
        if self.masks.len() >= MAX_MASKS {
            self.masks.clear();
        }
        self.masks.insert(key, Arc::clone(&mask));
        Some(mask)
    }

    /// For [`tt_core::capture::document::Document::hit`].
    pub(crate) fn extent(&mut self, text: &str, px: u32) -> Option<(u32, u32)> {
        self.mask(text, px).map(|m| (m.width(), m.height()))
    }
}

/// Collects glyph outlines, placed at `x`, `y` (baseline, y down), into one path.
struct GlyphPen {
    path: tiny_skia::PathBuilder,
    x: f32,
    y: f32,
}

impl OutlinePen for GlyphPen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.path.move_to(self.x + x, self.y - y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.path.line_to(self.x + x, self.y - y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (px, py) = (self.x, self.y);
        self.path.quad_to(px + cx, py - cy, px + x, py - y);
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (px, py) = (self.x, self.y);
        self.path
            .cubic_to(px + ax, py - ay, px + bx, py - by, px + x, py - y);
    }
    fn close(&mut self) {
        self.path.close();
    }
}

/// The bundled OFL face is independent of the machine's installed fonts.
fn hand(text: &str, px: u32) -> Option<TextMask> {
    let font = FontRef::new(include_bytes!("../../fonts/PatrickHand-Regular.ttf")).ok()?;
    let at = LocationRef::default();
    let unscaled = font.metrics(Size::unscaled(), at);
    // `px * 1.5` is the height from ascent to descent, not the em size
    let em =
        px as f32 * 1.5 * f32::from(unscaled.units_per_em) / (unscaled.ascent - unscaled.descent);
    let size = Size::new(em);
    let (metrics, advances) = (font.metrics(size, at), font.glyph_metrics(size, at));
    let (map, outlines) = (font.charmap(), font.outline_glyphs());
    let mut pen = GlyphPen {
        path: tiny_skia::PathBuilder::new(),
        x: 2.,
        y: metrics.ascent + 2.,
    };
    let mut width = 1.;
    // composed, so that an accent typed on its own finds its letter
    for ch in text.nfc() {
        if ch == '\n' {
            pen.x = 2.;
            pen.y += metrics.ascent - metrics.descent + metrics.leading;
            continue;
        }
        let id = map.map(ch).unwrap_or_default();
        if let Some(outline) = outlines.get(id) {
            outline.draw(size, &mut pen).ok()?;
        }
        pen.x += advances.advance_width(id).unwrap_or_default();
        width = f32::max(width, pen.x);
    }
    let w = width.ceil() as u32 + 4;
    let h = (pen.y - metrics.descent).ceil() as u32 + 4;
    let mut mask = tiny_skia::Mask::new(w, h)?;
    if let Some(path) = pen.path.finish() {
        mask.fill_path(&path, FillRule::Winding, true, Transform::identity());
    }
    TextMask::new(w, h, mask.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NoText;
    impl TextRaster for NoText {
        fn rasterise(&mut self, _: &str, _: u32) -> Option<TextMask> {
            None
        }
    }

    #[test]
    fn a_blur_is_never_taken_over_from_other_pixels() {
        let mut cache = TextCache::new(Box::new(NoText));
        let area = Rect {
            origin: Default::default(),
            width: 32,
            height: 32,
        };
        let mut base = Picture::new(32, 32, vec![255; 32 * 32 * 4]).expect("picture");
        let white = cache.blur(&base, area, &[], 8).expect("blur");
        // changed where it lies: same address, other pixels
        base.bgra_mut().fill(0);
        for p in base.bgra_mut().chunks_mut(4) {
            p[3] = 255;
        }
        let black = cache.blur(&base, area, &[], 8).expect("blur");
        assert_ne!(white, black);
        assert!(black.chunks(4).all(|p| p[..3] == [0, 0, 0]));
    }

    #[test]
    fn decomposed_vietnamese_is_drawn_like_composed() {
        let composed = hand("\u{1ebf}", 26).expect("mask");
        let decomposed = hand("e\u{302}\u{301}", 26).expect("mask");
        assert_eq!(composed.coverage(), decomposed.coverage());
    }
}
