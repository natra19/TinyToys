//! A comparison as the rows of a viewer.

use std::ops::Range;
use std::sync::Arc;

use crate::diff::{Comparison, DiffView, Row as DiffRow, RowKind, RowList, Side as DiffSide};
use crate::viewer::{Cell, Found, Layout, Mark, Row, RowSource, Side};

/// The rows of one view with the gaps that were opened. Opening one makes a new source, so
/// that a source never changes under the viewer's row index.
pub(super) struct DiffSource {
    list: RowList,
    view: DiffView,
    collapse: bool,
    /// The rows of the gaps opened, in order.
    opened: Vec<usize>,
}

impl DiffSource {
    pub(super) fn new(comparison: Arc<Comparison>, view: DiffView, collapse: bool) -> Self {
        Self {
            list: RowList::new(comparison, view, collapse),
            view,
            collapse,
            opened: Vec::new(),
        }
    }

    fn cell(&self, side: Side, line: usize, kind: RowKind, pair: Pair, cr: bool) -> Cell {
        let comparison = self.list.comparison();
        let start = comparison.line_range(diff_side(side), line).start;
        let words = pair
            .and_then(|(left, right)| comparison.words(left, right))
            .map(|words| match side {
                Side::Left => words.left,
                Side::Right => words.right,
            })
            .unwrap_or_default();
        let within = |range: Range<usize>| {
            let at = |byte: usize| u32::try_from(byte.saturating_sub(start)).unwrap_or(u32::MAX);
            at(range.start)..at(range.end)
        };
        Cell {
            side,
            line: narrow(line),
            mark: match kind {
                RowKind::Context => Mark::Context,
                RowKind::Added => Mark::Added,
                RowKind::Removed => Mark::Removed,
                RowKind::Changed => Mark::Changed,
            },
            words: words.into_iter().map(within).collect(),
            cr,
        }
    }
}

type Pair = Option<(usize, usize)>;

fn narrow(line: usize) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

fn diff_side(side: Side) -> DiffSide {
    match side {
        Side::Left => DiffSide::Left,
        Side::Right => DiffSide::Right,
    }
}

/// The side and line that stand for a row: the left one if it has one.
pub(super) fn place(row: DiffRow) -> Option<(Side, u32)> {
    match row {
        DiffRow::Lines { left, right, .. } => left
            .map(|line| (Side::Left, narrow(line)))
            .or_else(|| right.map(|line| (Side::Right, narrow(line)))),
        DiffRow::Gap { .. } => None,
    }
}

impl RowSource for DiffSource {
    fn layout(&self) -> Layout {
        match self.view {
            DiffView::SideBySide => Layout::SideBySide,
            DiffView::Unified => Layout::Unified,
        }
    }

    fn len(&self) -> usize {
        self.list.len()
    }

    fn row(&self, index: usize) -> Row {
        match self.list.row(index) {
            Some(DiffRow::Lines {
                kind,
                left,
                right,
                pair,
                left_cr,
                right_cr,
            }) => Row::Text {
                left: left.map(|line| self.cell(Side::Left, line, kind, pair, left_cr)),
                right: right.map(|line| self.cell(Side::Right, line, kind, pair, right_cr)),
            },
            Some(DiffRow::Gap { hidden }) => Row::Gap { hidden },
            None => Row::Gap { hidden: 0 },
        }
    }

    fn changes(&self) -> Vec<Range<usize>> {
        self.list.change_spans()
    }

    fn stub(&self, index: usize) -> Option<Side> {
        self.list.one_sided(index).map(|side| match side {
            DiffSide::Left => Side::Left,
            DiffSide::Right => Side::Right,
        })
    }

    fn toggled(&self, index: usize) -> Option<Arc<dyn RowSource>> {
        let comparison = self.list.comparison().clone();
        let mut next = Self::new(comparison, self.view, self.collapse);
        for &row in &self.opened {
            next.list.expand(row);
        }
        if !next.list.expand(index) {
            return None;
        }
        next.opened = self.opened.clone();
        next.opened.push(index);
        Some(Arc::new(next))
    }

    // without building cells: their word diffs would be worked out for every row
    fn find(&self, side: Side, line: u32) -> Option<Found> {
        let mut gap = None;
        for index in 0..self.list.len() {
            let row = self.list.row(index)?;
            let DiffRow::Lines { left, right, .. } = row else {
                gap = Some(index);
                continue;
            };
            let at = match side {
                Side::Left => left,
                Side::Right => right,
            };
            let Some(at) = at.map(narrow) else { continue };
            if at >= line {
                // the line is before this one: in the gap, if one came in between
                return Some(match gap {
                    Some(gap) if at > line => Found::Gap(gap),
                    _ => Found::Row(index),
                });
            }
            gap = None;
        }
        gap.map(Found::Gap)
    }
}
