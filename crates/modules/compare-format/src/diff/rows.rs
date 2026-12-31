//! The rows of one view of a comparison, found by index without building the list.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use super::{Block, Comparison, DiffView, Side};

/// Unchanged lines kept beside a change while collapsing.
const CONTEXT: usize = 3;
/// A run of hidden lines up to this long is shown instead of a gap.
const SHOWN_RUN: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    Context,
    Added,
    Removed,
    /// A paired line of a change, side by side only.
    Changed,
}

/// One row. Line numbers are 0-based; a missing side is a filler cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    /// `<hidden> unchanged lines`, expandable.
    Gap { hidden: usize },
    Lines {
        kind: RowKind,
        left: Option<usize>,
        right: Option<usize>,
        /// The `(left, right)` lines to ask [`Comparison::words`] for.
        pair: Option<(usize, usize)>,
        /// Show `␍` at the end of the left or the right line.
        left_cr: bool,
        right_cr: bool,
    },
}

#[derive(Debug)]
enum Part {
    Context {
        left: usize,
        right: usize,
    },
    Gap {
        block: usize,
        hidden: usize,
    },
    Change {
        left: Range<usize>,
        right: Range<usize>,
    },
}

/// The rows of a comparison in one view.
#[derive(Debug)]
pub struct RowList {
    comparison: Arc<Comparison>,
    view: DiffView,
    collapse: bool,
    expanded: HashSet<usize>,
    /// Each part with the row after its last one.
    parts: Vec<(usize, Part)>,
    changes: Vec<usize>,
}

impl RowList {
    pub fn new(comparison: Arc<Comparison>, view: DiffView, collapse: bool) -> Self {
        let mut list = Self {
            comparison,
            view,
            collapse,
            expanded: HashSet::new(),
            parts: Vec::new(),
            changes: Vec::new(),
        };
        list.rebuild();
        list
    }

    pub fn comparison(&self) -> &Arc<Comparison> {
        &self.comparison
    }

    pub fn len(&self) -> usize {
        self.parts.last().map_or(0, |part| part.0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The first row of change `change` (0-based, below [`Comparison::change_count`]).
    pub fn change_row(&self, change: usize) -> Option<usize> {
        self.changes.get(change).copied()
    }

    /// The rows of every change, in order.
    pub fn change_spans(&self) -> Vec<Range<usize>> {
        self.changes
            .iter()
            .filter_map(|&start| {
                let at = self.parts.partition_point(|part| part.0 <= start);
                self.parts.get(at).map(|part| start..part.0)
            })
            .collect()
    }

    /// The side with nothing on it, when `row` begins a change that only adds or only removes.
    pub fn one_sided(&self, row: usize) -> Option<Side> {
        match self.part(row) {
            Some((0, Part::Change { left, right })) if left.is_empty() && !right.is_empty() => {
                Some(Side::Left)
            }
            Some((0, Part::Change { left, right })) if right.is_empty() && !left.is_empty() => {
                Some(Side::Right)
            }
            _ => None,
        }
    }

    /// Shows the lines of the gap at `row`. False if that row is no gap.
    pub fn expand(&mut self, row: usize) -> bool {
        let Some((_, Part::Gap { block, .. })) = self.part(row) else {
            return false;
        };
        let block = *block;
        self.expanded.insert(block);
        self.rebuild();
        true
    }

    pub fn row(&self, row: usize) -> Option<Row> {
        let (offset, part) = self.part(row)?;
        Some(match part {
            Part::Context { left, right } => self.lines(
                RowKind::Context,
                Some(left + offset),
                Some(right + offset),
                None,
            ),
            Part::Gap { hidden, .. } => Row::Gap { hidden: *hidden },
            Part::Change { left, right } => self.change(left, right, offset),
        })
    }

    /// The part holding `row`, and the row's place in it.
    fn part(&self, row: usize) -> Option<(usize, &Part)> {
        let at = self.parts.partition_point(|part| part.0 <= row);
        let start = at.checked_sub(1).map_or(0, |before| self.parts[before].0);
        self.parts.get(at).map(|part| (row - start, &part.1))
    }

    fn change(&self, left: &Range<usize>, right: &Range<usize>, offset: usize) -> Row {
        let nth = |lines: &Range<usize>, n: usize| (n < lines.len()).then(|| lines.start + n);
        match self.view {
            DiffView::SideBySide => {
                let (left, right) = (nth(left, offset), nth(right, offset));
                let kind = match (left, right) {
                    (Some(_), Some(_)) => RowKind::Changed,
                    (Some(_), None) => RowKind::Removed,
                    _ => RowKind::Added,
                };
                self.lines(kind, left, right, left.zip(right))
            }
            // the removed block, then the added block
            DiffView::Unified => match offset.checked_sub(left.len()) {
                None => {
                    let pair = nth(left, offset).zip(nth(right, offset));
                    self.lines(RowKind::Removed, nth(left, offset), None, pair)
                }
                Some(added) => {
                    let pair = nth(left, added).zip(nth(right, added));
                    self.lines(RowKind::Added, None, nth(right, added), pair)
                }
            },
        }
    }

    fn lines(
        &self,
        kind: RowKind,
        left: Option<usize>,
        right: Option<usize>,
        pair: Option<(usize, usize)>,
    ) -> Row {
        let (left_cr, right_cr) = pair.map_or((false, false), |(l, r)| {
            self.comparison.carriage_returns(l, r)
        });
        Row::Lines {
            kind,
            left,
            right,
            pair,
            left_cr: left_cr && left.is_some(),
            right_cr: right_cr && right.is_some(),
        }
    }

    fn rebuild(&mut self) {
        let comparison = Arc::clone(&self.comparison);
        self.parts.clear();
        self.changes.clear();
        let mut end = 0;
        for (index, block) in comparison.blocks.iter().enumerate() {
            if block.changed {
                self.changes.push(end);
                end += match self.view {
                    DiffView::SideBySide => block.left.len().max(block.right.len()),
                    DiffView::Unified => block.left.len() + block.right.len(),
                };
                let part = Part::Change {
                    left: block.left.clone(),
                    right: block.right.clone(),
                };
                self.parts.push((end, part));
            } else {
                let last = index + 1 == comparison.blocks.len();
                end = self.equal(end, index, block, last);
            }
        }
    }

    /// Adds an unchanged run, collapsed where allowed, and returns the row after it.
    fn equal(&mut self, mut end: usize, index: usize, block: &Block, last: bool) -> usize {
        let length = block.left.len();
        // context only beside a change
        let lead = if index == 0 { 0 } else { CONTEXT.min(length) };
        let trail = if last { 0 } else { CONTEXT.min(length - lead) };
        let hidden = length - lead - trail;
        let context = |from: usize| Part::Context {
            left: block.left.start + from,
            right: block.right.start + from,
        };
        let mut push = |count: usize, part: Part| {
            if count > 0 {
                end += count;
                self.parts.push((end, part));
            }
        };
        if !self.collapse || hidden <= SHOWN_RUN || self.expanded.contains(&index) {
            push(length, context(0));
        } else {
            push(lead, context(0));
            let gap = Part::Gap {
                block: index,
                hidden,
            };
            push(1, gap);
            push(trail, context(length - trail));
        }
        end
    }
}
