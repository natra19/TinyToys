//! Reading a picture in overlapping slices, and putting what the slices say together. Pure.

/// One slice along one axis. A word belongs to the slice whose core holds its middle, so the
/// overlap yields it once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u32,
    pub len: u32,
    pub core_start: u32,
    pub core_end: u32,
}

impl Span {
    pub fn owns(&self, middle: f32) -> bool {
        middle >= self.core_start as f32 && middle < self.core_end as f32
    }
}

/// Slices of at most `max` covering `0..len`, neighbours sharing `overlap`.
pub(super) fn spans(len: u32, max: u32, overlap: u32) -> Vec<Span> {
    let overlap = overlap.min(max / 2);
    let mut out = Vec::new();
    let (mut start, mut core_start) = (0, 0);
    loop {
        let last = len - start <= max;
        let part = (len - start).min(max);
        let core_end = if last {
            // Also takes a middle that rounding put just outside.
            u32::MAX
        } else {
            start + part - overlap / 2
        };
        out.push(Span {
            start,
            len: part,
            core_start,
            core_end,
        });
        if last {
            return out;
        }
        core_start = core_end;
        start += part - overlap;
    }
}

/// A word with its box in pixels of the whole picture.
#[derive(Clone, Debug)]
pub(super) struct Word {
    pub text: String,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl Word {
    fn right(&self) -> f32 {
        self.left + self.width
    }
}

pub(super) type Line = Vec<Word>;

/// The lines of one row of slices, whose columns are given from left to right. A line cut by
/// a column edge is joined again.
pub(super) fn merge_columns(columns: Vec<Vec<Line>>) -> Vec<Line> {
    if columns.len() == 1 {
        // The engine's own order, which knows about columns of text.
        return columns.into_iter().flatten().collect();
    }
    let mut lines: Vec<Line> = Vec::new();
    for column in columns {
        let before = lines.len();
        for fragment in column {
            let joined = lines[..before]
                .iter_mut()
                .find(|line| continues(line, &fragment));
            match joined {
                Some(line) => line.extend(fragment),
                None => lines.push(fragment),
            }
        }
    }
    lines.sort_by(|a, b| {
        let key = |line: &Line| {
            line.first()
                .map(|word| (word.top + word.height / 2.0, word.left))
        };
        key(a)
            .partial_cmp(&key(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

/// Whether `next` carries on where `line` ends: much the same height, and close by.
fn continues(line: &Line, next: &Line) -> bool {
    let (Some(last), Some(first)) = (line.last(), next.first()) else {
        return false;
    };
    let shared = (last.top + last.height).min(first.top + first.height) - last.top.max(first.top);
    let height = last.height.min(first.height);
    let gap = first.left - last.right();
    shared > height / 2.0 && gap > -height && gap < 2.0 * last.height.max(first.height)
}

/// The text of the lines: words apart by a space, except between CJK characters, which are
/// written without.
pub(super) fn text(lines: &[Line]) -> String {
    let mut out = String::new();
    for line in lines.iter().filter(|line| !line.is_empty()) {
        if !out.is_empty() {
            out.push('\n');
        }
        for (index, word) in line.iter().enumerate() {
            let tight = index > 0
                && line[index - 1].text.chars().last().is_some_and(is_cjk)
                && word.text.chars().next().is_some_and(is_cjk);
            if index > 0 && !tight {
                out.push(' ');
            }
            out.push_str(&word.text);
        }
    }
    out
}

/// Chinese and Japanese characters and punctuation. Korean separates words.
fn is_cjk(c: char) -> bool {
    matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}'
        | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ff9f}')
}
