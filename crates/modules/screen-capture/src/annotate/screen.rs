//! The editor on the frozen overlay: a rendered copy of the selection, sent as patches with the
//! grips painted into them.

use tt_core::capture::{Picture, Point, Rect};

use super::{Editor, GRIP, Scene, cut};
use crate::render::RenderError;

impl Editor {
    /// What has to be painted on the overlay since the last call.
    pub(crate) fn patches(&mut self) -> Result<Vec<(Point, Picture)>, RenderError> {
        let scene = Scene {
            base: &self.base,
            document: &self.document,
            draft: self.draft.as_ref(),
        };
        let changed = self.view.update(scene, self.shown, &mut self.cache)?;
        let grips = self.grip_rects();
        let mut dirty: Vec<Rect> = changed.into_iter().collect();
        if grips != self.grips {
            dirty.extend(self.grips.iter().chain(&grips).copied());
        } else if changed.is_some() {
            dirty.extend(grips.iter().copied());
        }
        self.grips = grips;
        self.marked = self.outline();
        let Some(picture) = self.view.picture() else {
            return Ok(Vec::new());
        };
        let mut patches = Vec::new();
        for rect in dirty.into_iter().filter_map(|r| r.intersect(self.shown)) {
            let local = rect.translated(-self.shown.origin.x, -self.shown.origin.y);
            let mut part = cut(picture, local).ok_or(RenderError::Memory)?;
            for grip in &self.grips {
                paint_grip(&mut part, grip.translated(-rect.origin.x, -rect.origin.y));
            }
            patches.push((rect.translated(self.origin.x, self.origin.y).origin, part));
        }
        Ok(patches)
    }

    /// The pixels as they were, to take every drawing off the overlay again.
    pub(crate) fn original(&mut self) -> Option<(Point, Picture)> {
        self.view.picture()?;
        let picture = cut(&self.base, self.shown)?;
        let at = self.shown.translated(self.origin.x, self.origin.y);
        Some((at.origin, picture))
    }

    fn grip_rects(&self) -> Vec<Rect> {
        let side = self.scaled(GRIP);
        self.grip_points()
            .into_iter()
            .map(|p| Rect {
                origin: Point {
                    x: p.x - (side / 2) as i32,
                    y: p.y - (side / 2) as i32,
                },
                width: side,
                height: side,
            })
            .collect()
    }
}

/// A white square with a dark edge, readable on any content.
fn paint_grip(picture: &mut Picture, at: Rect) {
    let (width, height) = (picture.width() as i64, picture.height() as i64);
    for y in at.top().max(0)..at.bottom().min(height) {
        for x in at.left().max(0)..at.right().min(width) {
            let edge =
                x == at.left() || y == at.top() || x == at.right() - 1 || y == at.bottom() - 1;
            let shade = if edge { 0x18 } else { 0xFF };
            let start = (y * width + x) as usize * 4;
            picture.bgra_mut()[start..start + 4].copy_from_slice(&[shade, shade, shade, 0xFF]);
        }
    }
}
