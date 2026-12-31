//! The picture on screen, redrawn only where the scene changed.

use std::collections::HashSet;

use tt_core::capture::document::{Metrics, Shape, ShapeId};
use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Picture, Point, Rect};

use super::{Item, RenderError, Scene, TextCache, region};

/// A rendered area of one base picture and what was drawn into it. Make a new one for a new base
/// picture. It is for display: outputs come from [`super::export`].
#[derive(Default)]
pub(crate) struct View {
    area: Rect,
    picture: Option<Picture>,
    drawn: Vec<Item>,
}

impl View {
    pub(crate) fn picture(&self) -> Option<&Picture> {
        self.picture.as_ref()
    }

    /// Brings the view to the scene and returns what changed, in picture coordinates; `None` when
    /// nothing did. Another `area` (crop, scroll) redraws all of it. On an error the view is as
    /// before.
    pub(crate) fn update(
        &mut self,
        scene: Scene<'_>,
        area: Rect,
        text: &mut TextCache,
    ) -> Result<Option<Rect>, RenderError> {
        let area = area
            .intersect(scene.document.picture())
            .ok_or(RenderError::Empty)?;
        // The view holds one base picture, so mean colours already taken still hold.
        let items = scene.items(text, &self.drawn)?;
        let kept = self.picture.as_mut().filter(|_| self.area == area);
        let changed = match kept {
            None => {
                self.picture = Some(region(scene, &items, area, text)?);
                self.area = area;
                Some(area)
            }
            Some(picture) => {
                let mut changed: Option<Rect> = None;
                // Patches are rendered before any is pasted: an error leaves the view whole.
                let patches = dirty_rects(&self.drawn, &items, scene.document.scale())
                    .into_iter()
                    .filter_map(|r| r.intersect(area))
                    .map(|r| Ok((r, region(scene, &items, r, text)?)))
                    .collect::<Result<Vec<_>, RenderError>>()?;
                for (dirty, patch) in patches {
                    let at = dirty.translated(-area.origin.x, -area.origin.y);
                    paste(picture, &patch, at);
                    changed = Some(changed.map_or(dirty, |all| all.union(dirty)));
                }
                changed
            }
        };
        self.drawn = items;
        Ok(changed)
    }
}

/// What changed between two paints, for a display that draws itself (the preview's tiles).
#[derive(Default)]
pub(crate) struct Tracker {
    drawn: Vec<Item>,
}

impl Tracker {
    /// Rectangles of the picture that differ from the scene of the last call. No pixel is made.
    pub(crate) fn changed(
        &mut self,
        scene: Scene<'_>,
        text: &mut TextCache,
    ) -> Result<Vec<Rect>, RenderError> {
        let items = scene.items(text, &self.drawn)?;
        let rects = dirty_rects(&self.drawn, &items, scene.document.scale());
        self.drawn = items;
        Ok(rects)
    }
}

/// Rectangles holding every pixel that differs between drawing `old` and drawing `new`.
fn dirty_rects(old: &[Item], new: &[Item], scale: u32) -> Vec<Rect> {
    let same: HashSet<ShapeId> = new
        .iter()
        .filter(|n| old.contains(n))
        .map(|n| n.annotation.id)
        .collect();
    let unchanged = |i: &&Item| same.contains(&i.annotation.id);
    let gone_or_new = old.iter().chain(new).filter(|i| !unchanged(i));
    // Shapes that stayed but changed places in the order.
    let restacked = old
        .iter()
        .filter(unchanged)
        .zip(new.iter().filter(unchanged))
        .filter(|(a, b)| a.annotation.id != b.annotation.id)
        .flat_map(|(a, b)| [a, b]);
    let mut rects = Vec::new();
    for item in gone_or_new.chain(restacked) {
        footprint(item, scale, &mut rects);
    }
    let pixels = |r: &Rect| u64::from(r.width) * u64::from(r.height);
    let union = rects.iter().fold(Rect::default(), |all, &r| all.union(r));
    // Many overlapping rectangles cost more than the one around them.
    if rects.iter().map(pixels).sum::<u64>() >= pixels(&union) {
        rects.clear();
        rects.push(union);
    }
    rects
}

/// Longest stretch of a stroke covered by one rectangle.
const PIECE: u32 = 128;

/// Where a shape paints. Strokes are followed piece by piece, so that dragging a long arrow or a
/// large box does not redraw everything between its ends.
fn footprint(item: &Item, scale: u32, out: &mut Vec<Rect>) {
    let m = Metrics::new(item.annotation.style.width, scale);
    if item.annotation.style.variant != tt_core::capture::document::Variant::Plain {
        out.push(item.bounds);
        return;
    }
    let (path, pad): (Vec<Point>, u32) = match &item.annotation.shape {
        Shape::Arrow { from, to } => (vec![*from, *to], m.head_half.max(m.line)),
        Shape::Line { from, to } => (vec![*from, *to], m.line),
        Shape::Pen(points) => (points.to_vec(), m.line),
        Shape::Box(rect) => {
            let corner = |x: i64, y: i64| Point {
                x: x as i32,
                y: y as i32,
            };
            let (l, t, r, b) = (rect.left(), rect.top(), rect.right(), rect.bottom());
            let path = vec![
                corner(l, t),
                corner(r, t),
                corner(r, b),
                corner(l, b),
                corner(l, t),
            ];
            (path, m.outline)
        }
        _ => {
            out.push(item.bounds);
            return;
        }
    };
    let pad = pad + 3;
    let most = PIECE + 2 * pad + 1;
    let mut piece = Rect::default();
    for ends in path.windows(2) {
        let (a, b) = (ends[0], ends[1]);
        let steps = a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) / PIECE + 1;
        let along = |i: u32| {
            let part = |from: i32, to: i32| {
                let way = (i64::from(to) - i64::from(from)) * i64::from(i) / i64::from(steps);
                (i64::from(from) + way) as i32
            };
            Point {
                x: part(a.x, b.x),
                y: part(a.y, b.y),
            }
        };
        for i in 0..steps {
            let next = Rect::spanning(along(i), along(i + 1)).inflate(pad);
            let joined = piece.union(next);
            if joined.width <= most && joined.height <= most {
                piece = joined;
            } else {
                out.extend(piece.intersect(item.bounds));
                piece = next;
            }
        }
    }
    out.extend(piece.intersect(item.bounds));
}

/// Copies `patch` to `at` in `picture`.
fn paste(picture: &mut Picture, patch: &Picture, at: Rect) {
    let stride = picture.width() as usize * BYTES_PER_PIXEL;
    let row = patch.width() as usize * BYTES_PER_PIXEL;
    let first = at.origin.y as usize * stride + at.origin.x as usize * BYTES_PER_PIXEL;
    for (line, from) in patch.bgra().chunks_exact(row).enumerate() {
        let start = first + line * stride;
        picture.bgra_mut()[start..start + row].copy_from_slice(from);
    }
}
