//! The finished [`Shot`] of an edited selection.

use tt_core::capture::document::Document;
use tt_core::capture::names::Stamp;
use tt_core::capture::{Point, Rect};

use super::{Editor, cut};
use crate::flow::Failure;
use crate::shot::{Place, Shot};

impl Editor {
    /// The picture of `selection` with the drawings. The base also holds what drawings reach
    /// beyond the selection, so that none is moved or bent; the crop leaves it out.
    pub(crate) fn shot(
        &mut self,
        selection: Rect,
        taken: Stamp,
        place: Place,
    ) -> Result<Shot, Failure> {
        let selection = selection.translated(-self.origin.x, -self.origin.y);
        let scale = self.document.scale();
        let cache = &mut self.cache;
        let kept: Vec<_> = self
            .document
            .annotations()
            .iter()
            .map(|a| {
                let bounds = a.bounds(scale, &mut |text, px| {
                    cache.extent(text, px).unwrap_or_default()
                });
                (a, bounds)
            })
            .filter(|(_, bounds)| bounds.intersect(selection).is_some())
            .collect();
        let hull = kept
            .iter()
            .fold(selection, |all, (_, bounds)| all.union(*bounds))
            .intersect(self.document.picture())
            .ok_or(Failure::Memory)?;
        let base = cut(&self.base, hull).ok_or(Failure::Memory)?;
        let mut shot = Shot::new(base, taken, place).ok_or(Failure::Memory)?;
        let crop = selection.translated(-hull.origin.x, -hull.origin.y);
        let size = (shot.base.width(), shot.base.height());
        let mut document =
            Document::opened_on(size.0, size.1, scale, crop).ok_or(Failure::Memory)?;
        let Point { x, y } = hull.origin;
        for (annotation, _) in kept {
            document.adopt(annotation, annotation.shape.translated(-x, -y));
        }
        shot.document = document;
        Ok(shot)
    }
}
