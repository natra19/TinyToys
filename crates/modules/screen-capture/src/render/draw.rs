//! One shape onto the pixels of a region.

mod ink;
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};
use tt_core::capture::document::Variant;
use tt_core::capture::document::{Colour, HideStyle, Metrics, Shape, TextMask};
use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Point, Rect};

use super::pixels::{self, Span};
use super::{Item, RenderError, TextCache, hide};

/// Side of the squares of the picture that paths are rasterised in. The coverage of a pixel then
/// depends on the shape and its square only, never on which region is being drawn, so that a
/// redraw of a part matches the export bit for bit.
const TILE: i64 = 512;

/// The pixels of `rect` of the picture, premultiplied, blue first.
pub(super) struct Canvas<'a> {
    bytes: &'a mut [u8],
    rect: Rect,
    scale: u32,
    alpha: u8,
}

fn bgr(rgb: [u8; 3]) -> [u8; 3] {
    [rgb[2], rgb[1], rgb[0]]
}

/// The middle of a pixel.
fn middle(p: Point) -> (f32, f32) {
    (p.x as f32 + 0.5, p.y as f32 + 0.5)
}

fn polyline(points: &[(f32, f32)]) -> Option<Path> {
    let (&(x, y), rest) = points.split_first()?;
    let mut path = PathBuilder::new();
    path.move_to(x, y);
    for &(x, y) in rest {
        path.line_to(x, y);
    }
    path.finish()
}

fn rounded(rect: Rect, radius: f32) -> Option<Path> {
    let (left, top) = (rect.left() as f32, rect.top() as f32);
    let (right, bottom) = (rect.right() as f32, rect.bottom() as f32);
    let r = radius.min((right - left) / 2.0).min((bottom - top) / 2.0);
    // The control point distance of a quarter circle drawn as one cubic.
    let c = r * (1.0 - 0.552_285);
    let mut path = PathBuilder::new();
    path.move_to(left + r, top);
    path.line_to(right - r, top);
    path.cubic_to(right - c, top, right, top + c, right, top + r);
    path.line_to(right, bottom - r);
    path.cubic_to(right, bottom - c, right - c, bottom, right - r, bottom);
    path.line_to(left + r, bottom);
    path.cubic_to(left + c, bottom, left, bottom - c, left, bottom - r);
    path.line_to(left, top + r);
    path.cubic_to(left, top + c, left + c, top, left + r, top);
    path.close();
    path.finish()
}

impl<'a> Canvas<'a> {
    pub(super) fn new(bytes: &'a mut [u8], rect: Rect, scale: u32) -> Self {
        Self {
            bytes,
            rect,
            scale,
            alpha: 255,
        }
    }

    pub(super) fn draw(&mut self, item: &Item, text: &mut TextCache) -> Result<(), RenderError> {
        let style = item.annotation.style;
        let colour = style.colour;
        let m = Metrics::new(style.width, self.scale);
        match &item.annotation.shape {
            Shape::Arrow { .. } | Shape::Box(_) | Shape::Line { .. } | Shape::Ellipse(_) => {
                self.ink(item, &m)
            }
            Shape::Pen(points) => {
                let points: Vec<_> = points.iter().copied().map(middle).collect();
                if ink::edge(item) {
                    let under = Colour::Custom(colour.on_rgb());
                    self.stroke(polyline(&points), under, m.line + 2);
                }
                self.stroke(polyline(&points), colour, m.line);
            }
            Shape::Highlight(rect) => {
                self.pixels(*rect, super::filters::highlight(colour, item.median))
            }
            Shape::Hide { area, style } => {
                if let Some(patch) = &item.blur {
                    if let Some(clip) = self.rect.intersect(*area) {
                        let stride = self.stride();
                        for y in clip.top()..clip.bottom() {
                            let dst = (y - self.rect.top()) as usize * stride
                                + (clip.left() - self.rect.left()) as usize * 4;
                            let src = ((y - area.top()) as usize * area.width as usize
                                + (clip.left() - area.left()) as usize)
                                * 4;
                            let len = clip.width as usize * 4;
                            self.bytes[dst..dst + len].copy_from_slice(&patch[src..src + len]);
                        }
                    }
                } else {
                    self.hide(*area, *style, item.mean);
                }
            }
            Shape::Number { at } => self.badge(*at, item, &m, text)?,
            Shape::Text { at, text: content } => {
                let mask = text
                    .mask(content, item.annotation.mask_size(m.text_px))
                    .ok_or(RenderError::Text)?;
                let mut rgb = colour.rgb();
                if style.variant == Variant::Plate {
                    self.fill(rounded(item.bounds, 6.), rgb);
                    rgb = colour.on_rgb();
                } else if style.variant == Variant::Outline || ink::edge(item) {
                    let rad = if style.variant == Variant::Outline {
                        (m.text_px / 10).max(2) as i32
                    } else {
                        1
                    };
                    for dy in -rad..=rad {
                        for dx in -rad..=rad {
                            if dx * dx + dy * dy <= rad * rad + 1 {
                                self.mask(
                                    Point {
                                        x: at.x + dx,
                                        y: at.y + dy,
                                    },
                                    &mask,
                                    colour.on_rgb(),
                                    item.bounds,
                                );
                            }
                        }
                    }
                }
                self.mask(*at, &mask, rgb, item.bounds);
            }
        }
        Ok(())
    }

    fn stride(&self) -> usize {
        self.rect.width as usize * BYTES_PER_PIXEL
    }

    fn pixels(&mut self, rect: Rect, change: impl FnMut(&mut [u8])) {
        let stride = self.stride();
        if let Some(span) = Span::of(rect, self.rect) {
            pixels::for_each(self.bytes, stride, span, change);
        }
    }

    fn hide(&mut self, area: Rect, style: HideStyle, mean: Option<[u8; 3]>) {
        match style.cell_px(self.scale) {
            None => {
                self.pixels(area, |p| p.copy_from_slice(&[24, 20, 17, 255]));
                // Inside the opaque fill. Leave square corners dark.
                if area.width >= 6 && area.height >= 6 {
                    let (l, t, r, b) = (area.left(), area.top(), area.right(), area.bottom());
                    for edge in [
                        Rect::from_edges(l + 2, t, r - 2, t + 1),
                        Rect::from_edges(l + 2, b - 1, r - 2, b),
                        Rect::from_edges(l, t + 2, l + 1, b - 2),
                        Rect::from_edges(r - 1, t + 2, r, b - 2),
                    ] {
                        self.pixels(edge, |p| p.copy_from_slice(&[144, 137, 133, 255]));
                    }
                }
            }
            Some(cell) => {
                let stride = self.stride();
                let on = area.intersect(self.rect);
                if let (Some(on), Some(span)) = (on, Span::of(area, self.rect)) {
                    let at = (on.origin.x as usize, on.origin.y as usize);
                    hide::mosaic(self.bytes, stride, span, at, cell as usize, mean);
                }
            }
        }
    }

    fn stroke(&mut self, path: Option<Path>, colour: Colour, width: u32) {
        let stroke = Stroke {
            width: width as f32,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        self.fill(path.and_then(|p| p.stroke(&stroke, 1.0)), colour.rgb());
    }

    /// Fills `path`, given in picture coordinates, anti-aliased.
    fn fill(&mut self, path: Option<Path>, rgb: [u8; 3]) {
        let Some(path) = path else {
            return;
        };
        let around = path.bounds();
        let around = Rect::from_edges(
            around.left().floor() as i64 - 1,
            around.top().floor() as i64 - 1,
            around.right().ceil() as i64 + 1,
            around.bottom().ceil() as i64 + 1,
        );
        let Some(shown) = around.intersect(self.rect) else {
            return;
        };
        let tiles = |from: i64, to: i64| from.div_euclid(TILE)..=(to - 1).div_euclid(TILE);
        for row in tiles(shown.top(), shown.bottom()) {
            for column in tiles(shown.left(), shown.right()) {
                let (x, y) = (column * TILE, row * TILE);
                let square = Rect::from_edges(x, y, x + TILE, y + TILE);
                if let Some(window) = around.intersect(square) {
                    self.fill_window(&path, rgb, window);
                }
            }
        }
    }

    fn fill_window(&mut self, path: &Path, rgb: [u8; 3], window: Rect) {
        // Never empty, and at most a tile a side.
        let Some(mut mask) = Mask::new(window.width, window.height) else {
            return;
        };
        let shift = Transform::from_translate(-(window.left() as f32), -(window.top() as f32));
        mask.fill_path(path, FillRule::Winding, true, shift);
        self.coverage(window, mask.data(), rgb, window);
    }

    fn badge(
        &mut self,
        at: Point,
        item: &Item,
        m: &Metrics,
        text: &mut TextCache,
    ) -> Result<(), RenderError> {
        let colour = item.annotation.style.colour;
        let (x, y) = middle(at);
        let (radius, ring) = (m.badge_radius as f32, m.badge_ring as f32 / 2.0);
        let circle = |r: f32| PathBuilder::from_circle(x, y, r);
        self.fill(circle(radius + ring), [0xFF; 3]);
        self.fill(circle(radius - ring), colour.rgb());
        let mask = text
            .mask(&item.number.to_string(), m.digit_px)
            .ok_or(RenderError::Text)?;
        let corner = Point {
            x: at.x - (mask.width() / 2) as i32,
            y: at.y - (mask.height() / 2) as i32,
        };
        // Never outside the bounds, whatever size the font gives: a part redraw must match.
        self.mask(corner, &mask, colour.on_rgb(), item.bounds);
        Ok(())
    }

    fn mask(&mut self, at: Point, mask: &TextMask, rgb: [u8; 3], clip: Rect) {
        let whole = Rect {
            origin: at,
            width: mask.width(),
            height: mask.height(),
        };
        self.coverage(whole, mask.coverage(), rgb, clip);
    }

    /// Paints `rgb` over the pixels of `whole` as far as `coverage`, one byte each, says.
    fn coverage(&mut self, whole: Rect, coverage: &[u8], rgb: [u8; 3], clip: Rect) {
        let Some(on) = whole.intersect(clip).and_then(|r| r.intersect(self.rect)) else {
            return;
        };
        let stride = self.stride();
        let Some(span) = Span::of(on, self.rect) else {
            return;
        };
        let colour = bgr(rgb);
        let skip_x = (on.left() - whole.left()) as usize;
        let skip_y = (on.top() - whole.top()) as usize;
        for (line, row) in span.rows(stride).enumerate() {
            let start = (skip_y + line) * whole.width as usize + skip_x;
            let coverage = &coverage[start..start + span.width];
            let (pixels, _) = self.bytes[row].as_chunks_mut::<BYTES_PER_PIXEL>();
            for (pixel, &alpha) in pixels.iter_mut().zip(coverage) {
                if alpha > 0 {
                    pixels::blend(pixel, colour, pixels::mix(alpha, 0, self.alpha));
                }
            }
        }
    }
}
