//! Undo and redo. Every change is an [`Action`]; applying one gives the action that reverses it,
//! so a step holds at most one shape, never a picture.

use std::collections::VecDeque;

use super::resize::Scaling;
use super::{Annotation, ShapeId};
use crate::capture::geometry::Rect;

/// Steps that can be undone; older ones are dropped.
pub const MAX_STEPS: usize = 200;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Insert(usize, Annotation),
    Remove(usize),
    /// The annotation with the same id takes this one's place.
    Replace(Annotation),
    Shift(ShapeId, i32, i32),
    Reorder(usize, usize),
    Crop(Rect),
    Resize(Option<Scaling>),
}

impl Action {
    /// `None` when the shape it names is not there, which the document does not allow to happen.
    pub(super) fn apply(
        self,
        items: &mut Vec<Annotation>,
        crop: &mut Rect,
        scaling: &mut Option<Scaling>,
    ) -> Option<Self> {
        Some(match self {
            Self::Insert(index, annotation) => {
                let index = index.min(items.len());
                items.insert(index, annotation);
                Self::Remove(index)
            }
            Self::Remove(index) => {
                if index >= items.len() {
                    return None;
                }
                Self::Insert(index, items.remove(index))
            }
            Self::Replace(new) => {
                let old = items.iter_mut().find(|a| a.id == new.id)?;
                Self::Replace(std::mem::replace(old, new))
            }
            Self::Shift(id, dx, dy) => {
                let item = items.iter_mut().find(|a| a.id == id)?;
                item.shape = item.shape.translated(dx, dy);
                Self::Shift(id, -dx, -dy)
            }
            Self::Reorder(from, to) => {
                if from >= items.len() || to >= items.len() {
                    return None;
                }
                let item = items.remove(from);
                items.insert(to, item);
                Self::Reorder(to, from)
            }
            Self::Crop(new) => Self::Crop(std::mem::replace(crop, new)),
            Self::Resize(new) => Self::Resize(std::mem::replace(scaling, new)),
        })
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct History {
    undo: VecDeque<Action>,
    redo: Vec<Action>,
}

impl History {
    /// A new change: what could be redone is forgotten.
    pub(super) fn done(&mut self, back: Action) {
        self.redo.clear();
        self.redone(back);
    }

    pub(super) fn redone(&mut self, back: Action) {
        if self.undo.len() == MAX_STEPS {
            self.undo.pop_front();
        }
        self.undo.push_back(back);
    }

    pub(super) fn undone(&mut self, back: Action) {
        self.redo.push(back);
    }

    pub(super) fn take_undo(&mut self) -> Option<Action> {
        self.undo.pop_back()
    }

    pub(super) fn take_redo(&mut self) -> Option<Action> {
        self.redo.pop()
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub(super) fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
}
