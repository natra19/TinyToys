//! The text being typed, shown in a box over the picture.

use std::sync::Arc;

use tt_core::capture::document::{Metrics, Shape, ShapeId};
use tt_core::capture::{Picture, Point, Rect};

use super::{Editor, Scene};
use crate::render::render;

/// Smallest box, at 100 %.
const MIN_WIDTH: u32 = 200;
const MIN_HEIGHT: u32 = 80;
/// Stands in for the text being edited, so that the old one is not drawn under the box.
const BLANK: &str = "\u{200b}";

pub(super) struct TextEdit {
    id: Option<ShapeId>,
    /// Top left of the text, in picture pixels.
    at: Point,
    content: String,
    background: Arc<Picture>,
}

/// What the text box window shows. No `Debug`: the text must not reach a log.
#[derive(Clone, PartialEq)]
pub(crate) struct TextBox {
    /// Tells one box from the next.
    pub serial: u64,
    /// The box on the desktop; the text starts at its top left.
    pub rect: Rect,
    /// The content it starts with.
    pub initial: String,
    /// Em height in physical pixels.
    pub px: u32,
    pub colour: [u8; 3],
    /// The picture under the box, from its top left; smaller where the desktop ends.
    pub background: Arc<Picture>,
}

impl Editor {
    pub(crate) fn typing(&self) -> bool {
        self.text.is_some()
    }

    pub(super) fn open_text(&mut self, at: Point, under: Option<ShapeId>) {
        let existing = under.and_then(|id| match &self.document.get(id)?.shape {
            Shape::Text { at, text } => Some((id, *at, text.clone())),
            _ => None,
        });
        let (id, at, content) = match existing {
            Some((id, at, text)) => (Some(id), at, text),
            None => (None, at, String::new()),
        };
        self.draft = id.and_then(|id| {
            let style = self.document.get(id)?.style;
            let blank = Shape::Text {
                at,
                text: BLANK.to_owned(),
            };
            self.document.draft(Some(id), blank, style)
        });
        let rect = self.box_at(at);
        let scene = Scene {
            base: &self.base,
            document: &self.document,
            draft: self.draft.as_ref(),
        };
        let Ok(background) = render(scene, rect, &mut self.cache) else {
            self.draft = None;
            return;
        };
        self.texts += 1;
        self.text = Some(TextEdit {
            id,
            at,
            content,
            background: Arc::new(background),
        });
    }

    /// From the text to the end of the selection, and never too small to type in.
    fn box_at(&self, at: Point) -> Rect {
        let crop = self.document.crop();
        let room = |to: i64, from: i32| u32::try_from(to - i64::from(from)).unwrap_or(0);
        Rect {
            origin: at,
            width: room(crop.right(), at.x).max(self.scaled(MIN_WIDTH)),
            height: room(crop.bottom(), at.y).max(self.scaled(MIN_HEIGHT)),
        }
    }

    pub(crate) fn set_text(&mut self, content: String) {
        if let Some(edit) = &mut self.text {
            edit.content = content;
        }
    }

    /// Stores what was typed; an empty text is nothing, or removes the one it was.
    pub(crate) fn end_text(&mut self) {
        let Some(edit) = self.text.take() else {
            return;
        };
        self.draft = None;
        let content = edit.content.replace("\r\n", "\n");
        let shape = Shape::Text {
            at: edit.at,
            text: content.trim_end().to_owned(),
        };
        match edit.id {
            Some(id) => {
                self.document.set_shape(id, shape);
            }
            None => {
                self.document.add(shape, self.prefs.style);
            }
        }
    }

    pub(crate) fn text_box(&self) -> Option<TextBox> {
        let edit = self.text.as_ref()?;
        let style = edit
            .id
            .and_then(|id| self.document.get(id))
            .map_or(self.prefs.style, |a| a.style);
        Some(TextBox {
            serial: self.texts,
            rect: self
                .box_at(edit.at)
                .translated(self.origin.x, self.origin.y),
            initial: edit.content.clone(),
            px: Metrics::new(style.width, self.document.scale()).text_px,
            colour: style.colour.rgb(),
            background: Arc::clone(&edit.background),
        })
    }
}
