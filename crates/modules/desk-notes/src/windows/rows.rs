//! The lines of the reading state, made only when they are looked at.

use std::any::Any;
use std::cell::RefCell;
use std::ops::Range;

use slint::{Model, ModelNotify, ModelRc, ModelTracker, StyledText, VecModel};
use tt_core::notes::{Block, Line, lines, links, styled, summary};

use super::ui::{LineKind, NoteLine, NoteLink};

/// A longer line is drawn as plain text, in pieces of this size. The text layout stops at
/// 65,535 styled runs in one paragraph and the renderer at 32,767 pixels, and one element of
/// this size stays far below both.
pub(super) const PIECE: usize = 1000;

/// One element of the reading view: a line, or a piece of a long one.
struct Part {
    line: usize,
    content: Range<usize>,
}

#[derive(Default)]
struct Source {
    body: String,
    lines: Vec<Line>,
    parts: Vec<Part>,
}

impl Source {
    fn new(body: &str) -> Source {
        let lines = if body.is_empty() {
            Vec::new()
        } else {
            lines(body)
        };
        let mut parts = Vec::with_capacity(lines.len());
        for (at, line) in lines.iter().enumerate() {
            split(body, line.content.clone(), |content| {
                parts.push(Part { line: at, content });
            });
        }
        Source {
            body: body.to_owned(),
            lines,
            parts,
        }
    }

    /// What decides how a row looks.
    fn look(&self, row: usize) -> Option<(usize, &Block, bool, &str)> {
        let part = self.parts.get(row)?;
        let line = self.lines.get(part.line)?;
        let first = part.content.start == line.content.start;
        let text = &self.body[part.content.clone()];
        Some((part.line, &line.block, first, text))
    }

    fn row(&self, row: usize) -> Option<NoteLine> {
        let (line, block, first, content) = self.look(row)?;
        let whole = self.lines[line].content.len() <= PIECE;
        // a line that StyledText cannot show is drawn as plain text, so nothing disappears
        let marked = whole
            .then(|| styled(content))
            .flatten()
            .and_then(|safe| StyledText::from_markdown(&safe).ok());
        // only what is drawn as a link can be opened
        let found = marked.as_ref().map_or_else(Vec::new, |_| links(content));
        let found: Vec<NoteLink> = found
            .into_iter()
            .map(|(text, url)| NoteLink {
                text: text.into(),
                url: url.into(),
            })
            .collect();
        let text = marked.unwrap_or_else(|| StyledText::from_plain_text(content));
        let (mut kind, depth, label, done) = match block {
            Block::Blank => (LineKind::Blank, 0, "", false),
            Block::Paragraph => (LineKind::Paragraph, 0, "", false),
            Block::Heading => (LineKind::Heading, 0, "", false),
            Block::Bullet { depth } => (LineKind::Bullet, *depth, "", false),
            Block::Numbered { depth, label } => (LineKind::Numbered, *depth, label.as_str(), false),
            Block::Check { depth, done } => (LineKind::Check, *depth, "", *done),
        };
        // only the first piece carries the mark of the line
        if !first {
            kind = LineKind::Paragraph;
        }
        let range = if first {
            self.lines[line].range.start..self.parts[row].content.end
        } else {
            self.parts[row].content.clone()
        };
        Some(NoteLine {
            index: i32::try_from(line).unwrap_or(i32::MAX),
            kind,
            depth: depth.into(),
            label: label.into(),
            done,
            text,
            name: summary(&self.body[range]).title.into(),
            links: ModelRc::new(VecModel::from(found)),
        })
    }
}

/// Cuts `content` into pieces of at most [`PIECE`] bytes, after a space where there is one.
fn split(body: &str, content: Range<usize>, mut piece: impl FnMut(Range<usize>)) {
    let mut start = content.start;
    while content.end - start > PIECE {
        let limit = body.floor_char_boundary(start + PIECE);
        let end = body[start..limit]
            .rfind(' ')
            .filter(|at| *at > PIECE / 2)
            .map_or(limit, |at| start + at + 1);
        piece(start..end);
        start = end;
    }
    piece(start..content.end);
}

/// The rows of a note's text.
#[derive(Default)]
pub(super) struct Lines {
    source: RefCell<Source>,
    notify: ModelNotify,
}

impl Lines {
    /// Shows `body`, reporting only the rows that changed, so that the view keeps its place.
    pub(super) fn update(&self, body: &str) {
        if self.source.borrow().body == body {
            return;
        }
        let new = Source::new(body);
        let old = self.source.replace(new);
        let new = self.source.borrow();
        let (before, after) = (old.parts.len(), new.parts.len());
        let changed: Vec<usize> = (0..before.min(after))
            .filter(|row| old.look(*row) != new.look(*row))
            .collect();
        drop(new);
        if before.abs_diff(after) + changed.len() > 100 {
            self.notify.reset();
            return;
        }
        for row in changed {
            self.notify.row_changed(row);
        }
        if after > before {
            self.notify.row_added(before, after - before);
        } else if before > after {
            self.notify.row_removed(after, before - after);
        }
    }
}

impl Model for Lines {
    type Data = NoteLine;

    fn row_count(&self) -> usize {
        self.source.borrow().parts.len()
    }

    fn row_data(&self, row: usize) -> Option<NoteLine> {
        self.source.borrow().row(row)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// The byte offset where a click on a line puts the caret: its end.
pub(super) fn line_end(body: &str, index: usize) -> usize {
    lines(body)
        .get(index)
        .map_or(body.len(), |line| line.range.end)
}
