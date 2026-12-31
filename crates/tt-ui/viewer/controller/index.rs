//! Building the row index, here or on the owner's worker, and taking it over.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::{ROW_HEIGHT, Shown, State};
use crate::viewer::document::Side;
use crate::viewer::source::Content;
use crate::viewer::view::Frame;
use crate::viewer::wrap::RowIndex;

/// Indexing the rows of one content at one width; run it on a worker thread.
pub struct IndexJob {
    pub(super) content: Content,
    pub(super) columns: usize,
    pub(super) generation: u64,
    /// The rows from this one on moved down by this many.
    pub(super) shift: Option<(usize, usize)>,
    pub(super) cancel: Arc<AtomicBool>,
}

/// The outcome of an [`IndexJob`], for [`Viewer::install`].
pub struct Indexed {
    pub(super) content: Content,
    pub(super) index: RowIndex,
    pub(super) generation: u64,
    pub(super) shift: Option<(usize, usize)>,
}

impl IndexJob {
    /// Set when the viewer no longer wants the result.
    pub fn cancel_flag(&self) -> Arc<AtomicBool> {
        self.cancel.clone()
    }

    /// `None` when cancelled.
    pub fn run(self) -> Option<Indexed> {
        let index = RowIndex::build(&self.content, self.columns, &self.cancel)?;
        Some(Indexed {
            content: self.content,
            index,
            generation: self.generation,
            shift: self.shift,
        })
    }
}

impl State {
    /// The first visible line, to find it again after a new index.
    fn first_line(&self) -> Option<(usize, usize, f32)> {
        let shown = self.shown.as_ref()?;
        if shown.index.len() == 0 {
            return None;
        }
        let top = self.top().min(shown.index.len() - 1);
        let (row, k) = shown.index.locate(top);
        let layout = shown.content.rows.layout();
        let logical = shown.content.rows.row(row);
        let byte = logical.cell(layout, Side::Left).map_or(0, |c| {
            let line = shown.content.line(c);
            shown
                .index
                .segment(row, Side::Left, line, k)
                .map_or(line.len(), |s| s.start)
        });
        Some((row, byte, self.scroll - top as f32 * ROW_HEIGHT))
    }

    /// Returns a gap to open for a line that was asked for before there were rows.
    pub(super) fn install(&mut self, indexed: Indexed) -> Option<usize> {
        let first = self.first_line();
        let shift = |row: usize| match indexed.shift {
            Some((at, by)) if row > at => row + by,
            _ => row,
        };
        self.anchor.row = shift(self.anchor.row);
        self.caret.row = shift(self.caret.row);
        self.changes = indexed.content.rows.changes();
        self.shown = Some(Shown {
            content: indexed.content,
            index: indexed.index,
        });
        self.remap();
        self.pending = None;
        self.running = None;
        self.content_serial += 1;
        self.scroll_serial += 1;
        match first {
            Some((row, byte, rest)) => {
                let visual = self.visual_of(shift(row), Side::Left, byte, false);
                self.scroll = 0.0;
                self.scroll_to(visual as f32 * ROW_HEIGHT + rest);
            }
            None => self.scroll = 0.0,
        }
        let (side, line, column) = self.reveal.take()?;
        self.reveal(side, line, column)
    }

    pub(super) fn cancel(&mut self) {
        self.generation += 1;
        if let Some(flag) = self.running.take() {
            flag.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn job(&mut self, shift: Option<(usize, usize)>) -> Option<IndexJob> {
        if self.width <= 0.0 || self.cell <= 0.0 {
            return None;
        }
        let shown = self.shown.as_ref();
        let content = match &self.pending {
            Some(pending) => pending.clone(),
            None => shown?.content.clone(),
        };
        let columns = Frame::new(&content, self.width, self.cell).columns;
        if self.pending.is_none() && shown.is_some_and(|s| s.index.columns == columns) {
            return None;
        }
        self.cancel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.running = Some(cancel.clone());
        Some(IndexJob {
            content,
            columns,
            generation: self.generation,
            shift,
            cancel,
        })
    }
}
