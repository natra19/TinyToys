//! What a viewer remembers, and the geometry that follows from it.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use slint::{ModelRc, VecModel};

use super::{Pos, ROW_HEIGHT};
use crate::ui::{MapMark, ViewRow, ViewerView};
use crate::viewer::document::Side;
use crate::viewer::source::{Content, Found, Layout};
use crate::viewer::view::{Frame, Marks};
use crate::viewer::wrap::RowIndex;

pub(in crate::viewer) struct Shown {
    pub(super) content: Content,
    pub(super) index: RowIndex,
}

#[derive(Default)]
pub(in crate::viewer) struct State {
    pub(super) shown: Option<Shown>,
    /// Given but not yet indexed.
    pub(super) pending: Option<Content>,
    pub(super) width: f32,
    pub(super) height: f32,
    pub(super) cell: f32,
    pub(super) side: Side,
    pub(super) anchor: Pos,
    pub(super) caret: Pos,
    /// The caret is at the end of a wrapped row, not the start of the next.
    pub(super) upstream: bool,
    /// The column that Up and Down keep.
    pub(super) goal: Option<usize>,
    pub(super) scroll: f32,
    pub(super) scroll_serial: i32,
    pub(super) content_serial: i32,
    pub(super) go_to_line: bool,
    pub(super) dimmed: bool,
    pub(super) name: String,
    pub(super) generation: u64,
    pub(super) running: Option<Arc<AtomicBool>>,
    /// The changes of the shown content, as logical rows.
    pub(super) changes: Vec<Range<usize>>,
    /// The change the window is at.
    pub(super) change: Option<usize>,
    pub(super) map: Vec<MapMark>,
    pub(super) flash: (f32, f32),
    /// Raised by every jump; never reset, so that the component sees each one.
    pub(super) flash_serial: i32,
    /// Asked for before there were rows: a side and a 0-based line and column.
    pub(super) reveal: Option<(Side, u32, usize)>,
}

impl State {
    pub(super) fn frame(&self) -> Frame {
        self.shown.as_ref().map_or_else(Frame::default, |s| {
            Frame::new(&s.content, self.width, self.cell)
        })
    }

    pub(super) fn marks(&self) -> Marks {
        Marks {
            side: self.side,
            span: self.span(),
            caret: (self.caret.row, self.caret.byte, self.upstream),
        }
    }

    pub(super) fn visual_rows(&self) -> usize {
        self.shown
            .as_ref()
            .map_or(0, |s| s.index.len() + usize::from(s.index.capped))
    }

    /// Rows that fit in the view, at least one.
    pub(super) fn page(&self) -> usize {
        ((self.height / ROW_HEIGHT) as usize).max(1)
    }

    pub(super) fn top(&self) -> usize {
        (self.scroll / ROW_HEIGHT) as usize
    }

    pub(super) fn scroll_to(&mut self, y: f32) {
        let end = self.visual_rows() as f32 * ROW_HEIGHT - self.height;
        let y = y.min(end).max(0.0);
        if y != self.scroll {
            self.scroll = y;
            self.scroll_serial += 1;
        }
    }

    /// Scrolls no more than needed to show visual row `visual`.
    pub(super) fn show_row(&mut self, visual: usize) {
        let y = visual as f32 * ROW_HEIGHT;
        if y < self.scroll {
            self.scroll_to(y);
        } else if y + ROW_HEIGHT > self.scroll + self.height {
            self.scroll_to(y + ROW_HEIGHT - self.height);
        }
    }

    pub(super) fn view(&self, rows: ModelRc<ViewRow>) -> ViewerView {
        let frame = self.frame();
        let layout = self.shown.as_ref().map(|s| s.content.rows.layout());
        ViewerView {
            rows,
            layout: match layout {
                Some(Layout::SideBySide) => 1,
                Some(Layout::Unified) => 2,
                Some(Layout::Tree) => 3,
                Some(Layout::Plain) | None => 0,
            },
            gutter: frame.gutter,
            text_x: frame.text_x,
            half: frame.half,
            scroll: self.scroll,
            scroll_serial: self.scroll_serial,
            content_serial: self.content_serial,
            name: self.name.as_str().into(),
            go_to_line: self.go_to_line,
            dimmed: self.dimmed,
            marks: ModelRc::new(VecModel::from(self.map.clone())),
            flash_y: self.flash.0,
            flash_h: self.flash.1,
            flash_serial: self.flash_serial,
        }
    }

    /// The visual row of a position.
    pub(super) fn visual_of(&self, row: usize, side: Side, byte: usize, upstream: bool) -> usize {
        let Some(shown) = &self.shown else { return 0 };
        let row = row.min(shown.index.rows().saturating_sub(1));
        let layout = shown.content.rows.layout();
        let logical = shown.content.rows.row(row);
        let k = logical.cell(layout, side).map_or(0, |c| {
            let line = shown.content.line(c);
            shown.index.segment_of(row, side, line, byte, upstream).0
        });
        shown.index.first(row) + k.min(shown.index.height(row).saturating_sub(1))
    }

    /// Puts the caret on a document line, opening the gap that hides it. Returns the gap.
    pub(super) fn reveal(&mut self, side: Side, line: u32, column: usize) -> Option<usize> {
        let Some(shown) = &self.shown else {
            self.reveal = Some((side, line, column));
            return None;
        };
        match shown.content.rows.find(side, line) {
            Some(Found::Gap(row)) => {
                self.reveal = Some((side, line, column));
                return Some(row);
            }
            Some(Found::Row(row)) => {
                let layout = shown.content.rows.layout();
                let byte = shown
                    .content
                    .rows
                    .row(row)
                    .cell(layout, side)
                    .map_or(0, |c| {
                        let text = shown.content.line(c);
                        text.char_indices()
                            .nth(column)
                            .map_or(text.len(), |(at, _)| at)
                    });
                self.side = side;
                self.put(Pos { row, byte }, false);
                let visual = self.visual_of(row, side, byte, false);
                // a few lines of context above
                if visual < self.top() || visual >= self.top() + self.page() {
                    self.scroll_to(visual.saturating_sub(3) as f32 * ROW_HEIGHT);
                }
            }
            None => {}
        }
        None
    }
}
