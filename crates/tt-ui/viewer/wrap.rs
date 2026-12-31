//! Splitting lines into visual rows by display columns, never inside a grapheme cluster, and
//! the index from visual rows to logical rows.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

use super::document::{CANCEL_EVERY, Side};
use super::source::{Content, Layout, Row};

/// The most visual rows a view shows.
pub const ROW_CAP: usize = 500_000;
/// The widest a row is, in columns.
pub(crate) const MAX_COLUMNS: usize = 2_000;
/// The most bytes a row holds, so that zero-width text cannot make one endless row.
pub(crate) const MAX_ROW_BYTES: usize = 8_192;
/// A grapheme up to this long is never split.
const MAX_GRAPHEME: usize = 256;
/// Tab stops, in columns, for display only.
const TAB: usize = 4;
/// Lines longer than this keep marks, so that no row is found by scanning from the start.
const LONG_LINE: usize = 4096;
/// One mark per so many visual rows of a long line.
const MARK_EVERY: usize = 64;

/// One visual row of a line: bytes `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    pub(crate) start: usize,
    pub(crate) end: usize,
}

/// Characters that are shown as `·`: controls, and the marks that reorder text.
pub(crate) fn is_hidden(c: char) -> bool {
    (c.is_control() && c != '\t') || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Columns a grapheme takes when it starts at column `col` of a row `columns` wide.
pub(crate) fn width_at(grapheme: &str, col: usize, columns: usize) -> usize {
    match grapheme.chars().next() {
        Some('\t') => (TAB - col % TAB).min(columns.saturating_sub(col).max(1)),
        // "\r\n" never reaches here; a lone control is one mark
        Some(c) if is_hidden(c) => 1,
        _ => UnicodeWidthStr::width(grapheme),
    }
}

fn is_simple(line: &str) -> bool {
    line.bytes().all(|b| (0x20..0x7f).contains(&b))
}

/// The visual rows of `line` from byte `from`, which must start one. An empty line is one row.
pub(crate) fn segments(line: &str, from: usize, columns: usize) -> impl Iterator<Item = Segment> {
    let columns = columns.max(1);
    let mut start = Some(from);
    std::iter::from_fn(move || {
        let at = start?;
        let mut col = 0;
        // Only what a row can hold: a grapheme may be as long as the whole line.
        let mut limit = (at + MAX_ROW_BYTES + MAX_GRAPHEME).min(line.len());
        while !line.is_char_boundary(limit) {
            limit += 1;
        }
        let mut end = limit;
        for (offset, grapheme) in line[at..limit].grapheme_indices(true) {
            let width = width_at(grapheme, col, columns);
            let too_long = offset + grapheme.len() > MAX_ROW_BYTES;
            if offset > 0 && (too_long || (col > 0 && col + width > columns)) {
                end = at + offset;
                break;
            }
            if too_long {
                end = at + MAX_ROW_BYTES;
                while !line.is_char_boundary(end) {
                    end -= 1;
                }
                break;
            }
            col += width;
        }
        start = (end < line.len()).then_some(end);
        Some(Segment { start: at, end })
    })
}

struct Long {
    simple: bool,
    /// Start byte of every [`MARK_EVERY`]th visual row.
    marks: Vec<u32>,
    count: usize,
}

fn measure(line: &str, columns: usize) -> (usize, Option<Long>) {
    // at most two columns per byte, so a short line cannot wrap
    if line.len() * 2 <= columns && !line.contains('\t') {
        return (1, None);
    }
    let simple = is_simple(line);
    let mut marks = Vec::new();
    let count = if simple {
        line.len().div_ceil(columns).max(1)
    } else {
        let mut count = 0_usize;
        for segment in segments(line, 0, columns) {
            if line.len() > LONG_LINE && count.is_multiple_of(MARK_EVERY) {
                marks.push(segment.start as u32);
            }
            count += 1;
        }
        count
    };
    let long = (line.len() > LONG_LINE).then_some(Long {
        simple,
        marks,
        count,
    });
    (count, long)
}

/// Visual rows of a view at one width.
pub(crate) struct RowIndex {
    pub(crate) columns: usize,
    /// The first visual row of each logical row, then the total.
    starts: Vec<u32>,
    long: HashMap<(u32, u8), Long>,
    /// The view stops at [`ROW_CAP`].
    pub(crate) capped: bool,
}

/// The sides of a row that have text of their own.
pub(crate) fn sides(layout: Layout) -> &'static [Side] {
    match layout {
        Layout::SideBySide => &[Side::Left, Side::Right],
        _ => &[Side::Left],
    }
}

impl RowIndex {
    /// `None` when cancelled. Tree rows and gaps are one visual row each.
    pub(crate) fn build(content: &Content, columns: usize, cancel: &AtomicBool) -> Option<Self> {
        let columns = columns.clamp(1, MAX_COLUMNS);
        let layout = content.rows.layout();
        let mut index = Self {
            columns,
            starts: vec![0],
            long: HashMap::new(),
            capped: false,
        };
        let mut total = 0;
        for i in 0..content.rows.len() {
            if i.is_multiple_of(CANCEL_EVERY) && cancel.load(Ordering::Relaxed) {
                return None;
            }
            if total >= ROW_CAP {
                index.capped = true;
                break;
            }
            let row = content.rows.row(i);
            let mut height = 1;
            if let Row::Text { .. } = row {
                for &side in sides(layout) {
                    let Some(cell) = row.cell(layout, side) else {
                        continue;
                    };
                    let (count, long) = measure(content.line(cell), columns);
                    height = height.max(count);
                    if let Some(long) = long {
                        index.long.insert((i as u32, side.index() as u8), long);
                    }
                }
            }
            total += height;
            index.capped |= total > ROW_CAP;
            total = total.min(ROW_CAP);
            index.starts.push(total as u32);
        }
        Some(index)
    }

    /// Visual rows.
    pub(crate) fn len(&self) -> usize {
        self.starts.last().map_or(0, |&n| n as usize)
    }

    /// Logical rows that are in the view.
    pub(crate) fn rows(&self) -> usize {
        self.starts.len() - 1
    }

    pub(crate) fn first(&self, row: usize) -> usize {
        self.starts[row.min(self.rows())] as usize
    }

    pub(crate) fn height(&self, row: usize) -> usize {
        self.first(row + 1) - self.first(row)
    }

    /// The logical row of a visual row and the position inside it.
    pub(crate) fn locate(&self, visual: usize) -> (usize, usize) {
        let row = self
            .starts
            .partition_point(|&s| s as usize <= visual)
            .saturating_sub(1)
            .min(self.rows().saturating_sub(1));
        (row, visual.saturating_sub(self.first(row)))
    }

    /// The `k`th visual row of the line of `row` on `side`; `None` when the line has fewer.
    pub(crate) fn segment(&self, row: usize, side: Side, line: &str, k: usize) -> Option<Segment> {
        let columns = self.columns;
        let long = self.long.get(&(row as u32, side.index() as u8));
        if long.is_some_and(|l| k >= l.count) {
            return None;
        }
        if long.map_or_else(|| is_simple(line), |l| l.simple) {
            let start = k * columns;
            return (start < line.len() || k == 0).then(|| Segment {
                start,
                end: (start + columns).min(line.len()),
            });
        }
        let (from, skip) = match long {
            Some(l) => (l.marks[k / MARK_EVERY] as usize, k % MARK_EVERY),
            None => (0, k),
        };
        segments(line, from, columns).nth(skip)
    }

    /// The visual row, inside the line of `row`, that holds byte `byte`. A byte at a wrap point
    /// belongs to the next row, unless `upstream`.
    pub(crate) fn segment_of(
        &self,
        row: usize,
        side: Side,
        line: &str,
        byte: usize,
        upstream: bool,
    ) -> (usize, Segment) {
        let holds =
            |s: Segment| byte < s.end || (byte == s.end && (upstream || s.end == line.len()));
        let long = self.long.get(&(row as u32, side.index() as u8));
        let (from, mut k) = match long {
            _ if long.map_or_else(|| is_simple(line), |l| l.simple) => {
                let mut k = byte / self.columns;
                if k > 0 && byte.is_multiple_of(self.columns) && (upstream || byte == line.len()) {
                    k -= 1;
                }
                let segment = self.segment(row, side, line, k).unwrap_or(Segment {
                    start: 0,
                    end: line.len(),
                });
                return (k, segment);
            }
            Some(l) => {
                let mark = l.marks.partition_point(|&m| (m as usize) < byte);
                let mark = mark.saturating_sub(1);
                (l.marks[mark] as usize, mark * MARK_EVERY)
            }
            None => (0, 0),
        };
        let mut last = Segment {
            start: from,
            end: line.len(),
        };
        for segment in segments(line, from, self.columns) {
            last = segment;
            if holds(segment) {
                break;
            }
            k += 1;
        }
        (k, last)
    }
}

/// Display column of byte `byte` inside `segment`.
pub(crate) fn column_of(line: &str, segment: Segment, byte: usize, columns: usize) -> usize {
    let mut col = 0;
    for (offset, grapheme) in line[segment.start..segment.end].grapheme_indices(true) {
        if segment.start + offset >= byte {
            break;
        }
        col += width_at(grapheme, col, columns);
    }
    col
}

/// The grapheme boundary of `segment` closest to column `column`.
pub(crate) fn byte_at(line: &str, segment: Segment, column: f32, columns: usize) -> usize {
    let mut col = 0;
    for (offset, grapheme) in line[segment.start..segment.end].grapheme_indices(true) {
        let width = width_at(grapheme, col, columns);
        if column < col as f32 + width as f32 / 2.0 {
            return segment.start + offset;
        }
        col += width;
    }
    segment.end
}

#[cfg(test)]
mod tests;
