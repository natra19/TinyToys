//! Caret movement and the text a selection copies.

use unicode_segmentation::UnicodeSegmentation;

use super::{Pos, Shown, State};
use crate::viewer::document::Side;
use crate::viewer::source::{Cell, Layout, Row};
use crate::viewer::view::Span;
use crate::viewer::wrap::{byte_at, column_of};

/// A step of the caret.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Motion {
    Left,
    Right,
    /// Visual rows, negative upwards.
    Lines(isize),
    RowStart,
    RowEnd,
    Top,
    Bottom,
}

/// The cell of `row` that a selection on `side` runs through.
fn cell_of(shown: &Shown, row: usize, side: Side) -> Option<Cell> {
    let layout = shown.content.rows.layout();
    shown.content.rows.row(row).cell(layout, side).cloned()
}

fn text_of(shown: &Shown, row: usize, side: Side) -> &str {
    cell_of(shown, row, side).map_or("", |c| shown.content.line(&c))
}

/// A row the caret can be on: it has text on `side`, or is a gap.
fn stops(shown: &Shown, row: usize, side: Side) -> bool {
    matches!(shown.content.rows.row(row), Row::Gap { .. } | Row::Node(_))
        || cell_of(shown, row, side).is_some()
}

impl State {
    pub(super) fn span(&self) -> Span {
        let (a, b) = (self.anchor, self.caret);
        let (start, end) = (a.min(b), a.max(b));
        Span {
            start: (start.row, start.byte),
            end: (end.row, end.byte),
        }
    }

    pub(super) fn put(&mut self, at: Pos, extend: bool) {
        self.caret = at;
        self.upstream = false;
        self.goal = None;
        if !extend {
            self.anchor = at;
        }
    }

    /// The nearest row from `row` on, going `down` or up, that the caret can be on.
    fn stop_from(&self, row: usize, down: bool) -> Option<usize> {
        let shown = self.shown.as_ref()?;
        let rows = shown.index.rows();
        if down {
            (row..rows).find(|&r| stops(shown, r, self.side))
        } else {
            (0..=row.min(rows.checked_sub(1)?))
                .rev()
                .find(|&r| stops(shown, r, self.side))
        }
    }

    fn row_end(&self, row: usize) -> Pos {
        let byte = self
            .shown
            .as_ref()
            .map_or(0, |s| text_of(s, row, self.side).len());
        Pos { row, byte }
    }

    fn step_left(&self, extend: bool) -> Option<(Side, Pos)> {
        let shown = self.shown.as_ref()?;
        let Pos { row, byte } = self.caret;
        if byte > 0 {
            let line = text_of(shown, row, self.side);
            let before = line[..byte.min(line.len())].graphemes(true).next_back()?;
            let byte = byte.min(line.len()) - before.len();
            return Some((self.side, Pos { row, byte }));
        }
        let beside = shown.content.rows.layout() == Layout::SideBySide;
        if beside
            && !extend
            && self.side == Side::Right
            && cell_of(shown, row, Side::Left).is_some()
        {
            let byte = text_of(shown, row, Side::Left).len();
            return Some((Side::Left, Pos { row, byte }));
        }
        let above = self.stop_from(row.checked_sub(1)?, false)?;
        Some((self.side, self.row_end(above)))
    }

    fn step_right(&self, extend: bool) -> Option<(Side, Pos)> {
        let shown = self.shown.as_ref()?;
        let Pos { row, byte } = self.caret;
        let line = text_of(shown, row, self.side);
        if byte < line.len() {
            let next = line[byte..].graphemes(true).next()?;
            let byte = byte + next.len();
            return Some((self.side, Pos { row, byte }));
        }
        let beside = shown.content.rows.layout() == Layout::SideBySide;
        if beside
            && !extend
            && self.side == Side::Left
            && cell_of(shown, row, Side::Right).is_some()
        {
            return Some((Side::Right, Pos { row, byte: 0 }));
        }
        let below = self.stop_from(row + 1, true)?;
        Some((
            self.side,
            Pos {
                row: below,
                byte: 0,
            },
        ))
    }

    /// The position at `column` of visual row `visual`, or of the next one that way that has
    /// text on this side.
    pub(super) fn at_visual(&self, visual: usize, column: f32, down: bool) -> Option<(Pos, bool)> {
        let shown = self.shown.as_ref()?;
        let last = shown.index.len().checked_sub(1)?;
        let mut visual = visual.min(last);
        loop {
            let (row, k) = shown.index.locate(visual);
            if matches!(shown.content.rows.row(row), Row::Gap { .. }) {
                return Some((Pos { row, byte: 0 }, false));
            }
            if let Some(cell) = cell_of(shown, row, self.side) {
                let line = shown.content.line(&cell);
                if let Some(segment) = shown.index.segment(row, self.side, line, k) {
                    let byte = byte_at(line, segment, column, shown.index.columns);
                    let upstream = byte == segment.end && segment.end < line.len();
                    return Some((Pos { row, byte }, upstream));
                }
            }
            match down {
                true if visual < last => visual += 1,
                false if visual > 0 => visual -= 1,
                _ => return None,
            }
        }
    }

    fn step_lines(&mut self, by: isize, extend: bool) {
        let visual = self.visual_of(self.caret.row, self.side, self.caret.byte, self.upstream);
        let goal = self.goal.unwrap_or_else(|| self.caret_column());
        let target = visual.saturating_add_signed(by);
        if let Some((pos, upstream)) = self.at_visual(target, goal as f32, by > 0) {
            // no row that way: stay
            if (self.visual_of(pos.row, self.side, pos.byte, upstream) > visual) == (by > 0) {
                self.put(pos, extend);
                self.upstream = upstream;
            }
        }
        self.goal = Some(goal);
    }

    fn caret_column(&self) -> usize {
        let Some(shown) = &self.shown else { return 0 };
        let line = text_of(shown, self.caret.row, self.side);
        let (_, segment) = shown.index.segment_of(
            self.caret.row,
            self.side,
            line,
            self.caret.byte,
            self.upstream,
        );
        column_of(line, segment, self.caret.byte, shown.index.columns)
    }

    fn row_edge(&mut self, end: bool, extend: bool) {
        let Some(shown) = &self.shown else { return };
        let row = self.caret.row;
        let line = text_of(shown, row, self.side);
        let (_, segment) =
            shown
                .index
                .segment_of(row, self.side, line, self.caret.byte, self.upstream);
        let byte = if end { segment.end } else { segment.start };
        let upstream = end && byte < line.len();
        self.put(Pos { row, byte }, extend);
        self.upstream = upstream;
    }

    pub(super) fn motion(&mut self, motion: Motion, extend: bool) {
        let target = match motion {
            Motion::Left => self.step_left(extend),
            Motion::Right => self.step_right(extend),
            Motion::Lines(by) => return self.step_lines(by, extend),
            Motion::RowStart => return self.row_edge(false, extend),
            Motion::RowEnd => return self.row_edge(true, extend),
            Motion::Top => self
                .stop_from(0, true)
                .map(|row| (self.side, Pos { row, byte: 0 })),
            Motion::Bottom => self
                .stop_from(usize::MAX, false)
                .map(|row| (self.side, self.row_end(row))),
        };
        if let Some((side, pos)) = target {
            self.side = side;
            self.put(pos, extend);
        }
    }

    /// In a tree every row is one stop.
    pub(super) fn tree_move(&mut self, motion: Motion) {
        let Some(shown) = &self.shown else { return };
        let last = shown.index.rows().saturating_sub(1);
        let row = match motion {
            Motion::Lines(by) => self.caret.row.saturating_add_signed(by).min(last),
            Motion::Top => 0,
            Motion::Bottom => last,
            _ => self.caret.row,
        };
        self.put(Pos { row, byte: 0 }, false);
    }

    pub(super) fn select_all(&mut self) {
        if let (Some(first), Some(last)) =
            (self.stop_from(0, true), self.stop_from(usize::MAX, false))
        {
            self.anchor = Pos {
                row: first,
                byte: 0,
            };
            self.caret = self.row_end(last);
            self.upstream = false;
        }
    }

    /// The source text of the selection, or of the caret's line when nothing is selected.
    pub(super) fn selected_text(&self) -> Option<String> {
        let shown = self.shown.as_ref()?;
        let span = self.span();
        if span.is_empty() {
            let cell = cell_of(shown, self.caret.row, self.side)?;
            return Some(shown.content.line(&cell).to_owned());
        }
        match shown.content.rows.layout() {
            Layout::Unified => self.joined(shown, span),
            _ => self.slice(shown, span),
        }
    }

    /// The nearest row from `row` on with text on this side.
    fn text_row(&self, row: usize, down: bool) -> Option<(usize, Cell)> {
        let shown = self.shown.as_ref()?;
        let rows = shown.index.rows();
        let found = |r| cell_of(shown, r, self.side).map(|c| (r, c));
        if down {
            (row..rows).find_map(found)
        } else {
            (0..=row.min(rows.checked_sub(1)?)).rev().find_map(found)
        }
    }

    /// One document between the two ends: real tabs and line breaks, hidden lines included.
    fn slice(&self, shown: &Shown, span: Span) -> Option<String> {
        let document = shown.content.document(self.side)?;
        let to_the_end = span.end.0 + 1 >= shown.index.rows()
            && span.end.1 >= text_of(shown, span.end.0, self.side).len();
        // all of it, with the final line break and what gaps hide at both ends
        if span.start == (0, 0) && to_the_end {
            return Some(document.text().to_owned());
        }
        let (row, cell) = self.text_row(span.start.0, true)?;
        let byte = if row == span.start.0 { span.start.1 } else { 0 };
        let from = document.offset(cell.line as usize, byte);
        let (row, cell) = self.text_row(span.end.0, false)?;
        let byte = if row == span.end.0 {
            span.end.1
        } else {
            usize::MAX
        };
        let to = document.offset(cell.line as usize, byte);
        document.text().get(from..to).map(str::to_owned)
    }

    /// Unified view: the lines as shown, without signs.
    fn joined(&self, shown: &Shown, span: Span) -> Option<String> {
        let eol = shown.content.document(Side::Left)?.eol();
        let mut lines = Vec::new();
        for row in span.start.0..=span.end.0.min(shown.index.rows().saturating_sub(1)) {
            let Some(cell) = cell_of(shown, row, self.side) else {
                continue;
            };
            let line = shown.content.line(&cell);
            let from = if row == span.start.0 { span.start.1 } else { 0 };
            let to = if row == span.end.0 {
                span.end.1
            } else {
                line.len()
            };
            lines.push(line.get(from..to.min(line.len()))?);
        }
        Some(lines.join(eol))
    }
}
