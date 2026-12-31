//! The editor document: crop, shapes, numbering, undo and redo. The base picture is held beside
//! it by the caller; neither the document nor its history holds pixels.
//!
//! All places are pixels of the base picture, whatever the crop is.

mod history;
mod resize;
mod shape;
mod style;
mod text;

use super::geometry::{Point, Rect};
use history::{Action, History};
use resize::Scaling;

pub use history::MAX_STEPS;
pub use resize::{MAX_OUTPUT_BYTES, MAX_OUTPUT_SIDE, ResizeError, check_size};
pub use shape::{Grip, MAX_PEN_POINTS, MAX_TEXT_CHARS, Shape};
pub use style::{Colour, Edge, HideStyle, MAX_CELL, MIN_CELL, Metrics, Style, Variant, Width};
pub use text::{TextMask, TextRaster};

/// Names one shape for as long as the document lives. Later shapes have larger ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShapeId(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Annotation {
    pub id: ShapeId,
    pub shape: Shape,
    pub style: Style,
}

/// The size in pixels of a text set at a height in pixels.
pub type Extent<'a> = dyn FnMut(&str, u32) -> (u32, u32) + 'a;

#[derive(Clone, Debug)]
pub struct Document {
    /// The base picture, from (0, 0).
    picture: Rect,
    scale: u32,
    crop: Rect,
    /// How the cropped picture is scaled on the way out.
    scaling: Option<Scaling>,
    /// Bottom first.
    items: Vec<Annotation>,
    next_id: u64,
    history: History,
}

impl Document {
    /// For a base picture of this size taken on a monitor at `scale` percent. `None` for an empty
    /// picture.
    pub fn new(width: u32, height: u32, scale: u32) -> Option<Self> {
        let picture = Rect {
            origin: Point::default(),
            width,
            height,
        };
        (!picture.is_empty()).then(|| Self {
            picture,
            scale: scale.clamp(100, 500),
            crop: picture,
            scaling: None,
            items: Vec::new(),
            next_id: 0,
            history: History::default(),
        })
    }

    /// [`Self::new`] already cropped to `crop`, which is not a step to undo. A crop that misses
    /// the picture is ignored.
    pub fn opened_on(width: u32, height: u32, scale: u32, crop: Rect) -> Option<Self> {
        let mut document = Self::new(width, height, scale)?;
        document.crop = crop.intersect(document.picture).unwrap_or(document.picture);
        Some(document)
    }

    /// The whole base picture.
    pub fn picture(&self) -> Rect {
        self.picture
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    /// The part that is shown and exported.
    pub fn crop(&self) -> Rect {
        self.crop
    }

    /// The size [`Self::output_size`] gives a part of the picture of this size.
    pub fn scaled(&self, width: u32, height: u32) -> (u32, u32) {
        self.scaling
            .map_or((width, height), |s| s.apply(width, height))
    }

    /// The size of the picture that is shown and exported: the crop, resized.
    pub fn output_size(&self) -> (u32, u32) {
        self.scaled(self.crop.width, self.crop.height)
    }

    /// Whether the outputs differ in size from the crop.
    pub fn is_resized(&self) -> bool {
        self.output_size() != (self.crop.width, self.crop.height)
    }

    /// Bottom first.
    pub fn annotations(&self) -> &[Annotation] {
        &self.items
    }

    pub fn get(&self, id: ShapeId) -> Option<&Annotation> {
        self.items.iter().find(|a| a.id == id)
    }

    /// The figure a number shape shows: its rank by creation among the number shapes there are.
    /// Also answers for a draft that is not added yet.
    pub fn number_of(&self, id: ShapeId) -> u32 {
        let earlier = self
            .items
            .iter()
            .filter(|a| a.id < id && matches!(a.shape, Shape::Number { .. }))
            .count();
        u32::try_from(earlier).map_or(u32::MAX, |n| n.saturating_add(1))
    }

    /// The annotation as it would be stored, to show while the pointer is still down; `None` when
    /// it is too small or empty to keep. `id` is that of the shape being changed, if any.
    pub fn draft(&self, id: Option<ShapeId>, shape: Shape, style: Style) -> Option<Annotation> {
        Some(Annotation {
            id: id.unwrap_or(ShapeId(self.next_id)),
            shape: shape.normalised(self.picture, self.scale)?,
            style,
        })
    }

    /// Adds a shape on top. `None` when it is too small or empty.
    pub fn add(&mut self, shape: Shape, style: Style) -> Option<ShapeId> {
        let annotation = self.draft(None, shape, style)?;
        let id = annotation.id;
        self.next_id += 1;
        self.run(Action::Insert(self.items.len(), annotation));
        Some(id)
    }

    /// Adds an annotation of another document on top, moved to `shape`. It keeps its id, so
    /// that a sketch keeps its strokes and numbers their order. `None` when too small or empty,
    /// or when the id is taken.
    pub fn adopt(&mut self, from: &Annotation, shape: Shape) -> Option<ShapeId> {
        if self.get(from.id).is_some() {
            return None;
        }
        let annotation = self.draft(Some(from.id), shape, from.style)?;
        self.next_id = self.next_id.max(from.id.0.saturating_add(1));
        self.run(Action::Insert(self.items.len(), annotation));
        Some(from.id)
    }

    /// Replaces the geometry or content of a shape. A shape that became empty is removed.
    pub fn set_shape(&mut self, id: ShapeId, shape: Shape) -> bool {
        let Some(old) = self.get(id) else {
            return false;
        };
        let style = old.style;
        match self.draft(Some(id), shape, style) {
            Some(new) if new == *old => false,
            Some(new) => {
                self.run(Action::Replace(new));
                true
            }
            None => self.remove(id),
        }
    }

    pub fn restyle(&mut self, id: ShapeId, style: Style) -> bool {
        let Some(old) = self.get(id).filter(|a| a.style != style) else {
            return false;
        };
        let new = Annotation {
            style,
            ..old.clone()
        };
        self.run(Action::Replace(new));
        true
    }

    /// Moves a shape, no further than the edge of the picture.
    pub fn move_by(&mut self, id: ShapeId, dx: i32, dy: i32) -> bool {
        let Some(annotation) = self.get(id) else {
            return false;
        };
        let (dx, dy) = annotation.shape.allowed_move(dx, dy, self.picture);
        if (dx, dy) == (0, 0) {
            return false;
        }
        self.run(Action::Shift(id, dx, dy));
        true
    }

    pub fn remove(&mut self, id: ShapeId) -> bool {
        let Some(index) = self.index(id) else {
            return false;
        };
        self.run(Action::Remove(index));
        true
    }

    /// Puts a shape at `to` in the order from the bottom; past the end means on top.
    pub fn reorder(&mut self, id: ShapeId, to: usize) -> bool {
        let Some(from) = self.index(id) else {
            return false;
        };
        let to = to.min(self.items.len() - 1);
        if from == to {
            return false;
        }
        self.run(Action::Reorder(from, to));
        true
    }

    /// Crops to the part of `rect` that is on the picture.
    pub fn set_crop(&mut self, rect: Rect) -> bool {
        match rect.intersect(self.picture) {
            Some(crop) if crop != self.crop => {
                self.run(Action::Crop(crop));
                true
            }
            _ => false,
        }
    }

    /// Makes the cropped picture come out at `width` by `height`. Sizes are relative to the
    /// crop, so its own size undoes an earlier resize without loss. `Ok(false)` when nothing
    /// changes.
    pub fn resize(&mut self, width: u32, height: u32) -> Result<bool, ResizeError> {
        check_size(width, height)?;
        if (width, height) == self.output_size() {
            return Ok(false);
        }
        self.run(Action::Resize(Scaling::between(self.crop, width, height)));
        Ok(true)
    }

    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    pub fn undo(&mut self) -> bool {
        let Some(action) = self.history.take_undo() else {
            return false;
        };
        if let Some(back) = action.apply(&mut self.items, &mut self.crop, &mut self.scaling) {
            self.history.undone(back);
        }
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(action) = self.history.take_redo() else {
            return false;
        };
        if let Some(back) = action.apply(&mut self.items, &mut self.crop, &mut self.scaling) {
            self.history.redone(back);
        }
        true
    }

    /// The topmost shape within `reach` pixels of `p`, among those inside the crop.
    pub fn hit(&self, p: Point, reach: u32, extent: &mut Extent<'_>) -> Option<ShapeId> {
        if !self.crop.contains(p) {
            return None;
        }
        self.items
            .iter()
            .rev()
            .find(|a| a.hits(p, reach, self.scale, extent))
            .map(|a| a.id)
    }

    fn index(&self, id: ShapeId) -> Option<usize> {
        self.items.iter().position(|a| a.id == id)
    }

    fn run(&mut self, action: Action) {
        if let Some(back) = action.apply(&mut self.items, &mut self.crop, &mut self.scaling) {
            self.history.done(back);
        }
    }
}

#[cfg(test)]
mod tests;
