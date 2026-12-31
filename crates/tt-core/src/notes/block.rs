//! One block per line, and the two-line summary of a note.

use std::fmt;
use std::ops::Range;

use super::inline;

#[cfg(test)]
mod tests;

/// Longest part of a line that a summary looks at, in bytes.
const SUMMARY_LINE_BYTES: usize = 400;

/// What a line is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Blank,
    Paragraph,
    Heading,
    Bullet {
        depth: u8,
    },
    /// `label` is the number as written, with its dot: `3.`.
    Numbered {
        depth: u8,
        label: String,
    },
    Check {
        depth: u8,
        done: bool,
    },
}

/// A line of a note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The line without its line ending.
    pub range: Range<usize>,
    pub block: Block,
    /// The part after the marker. The whole line for a paragraph, empty for a blank line.
    pub content: Range<usize>,
}

/// Splits `body` at LF (a CR before it belongs to the ending). There is always at least one line,
/// and a final line break gives a final empty one.
pub fn lines(body: &str) -> Vec<Line> {
    raw_lines(body)
        .map(|range| parse_line(body, range))
        .collect()
}

/// The line ranges of [`lines`].
pub(super) fn raw_lines(body: &str) -> impl Iterator<Item = Range<usize>> {
    let mut start = 0;
    body.split('\n').map(move |piece| {
        let from = start;
        start += piece.len() + 1;
        let with_ending = start <= body.len();
        let text = match piece.strip_suffix('\r') {
            Some(text) if with_ending => text,
            _ => piece,
        };
        from..from + text.len()
    })
}

pub(super) fn parse_line(body: &str, range: Range<usize>) -> Line {
    let text = &body[range.clone()];
    let (block, offset) = classify(text);
    let content = range.start + offset..range.end;
    Line {
        range,
        block,
        content,
    }
}

/// The block of a line and where its content starts.
fn classify(text: &str) -> (Block, usize) {
    if text.trim().is_empty() {
        return (Block::Blank, text.len());
    }
    let indent = text.len() - text.trim_start_matches([' ', '\t']).len();
    let columns: usize = text[..indent]
        .bytes()
        .map(|b| if b == b'\t' { 2 } else { 1 })
        .sum();
    let depth = u8::try_from(columns / 2).unwrap_or(u8::MAX);
    let rest = &text[indent..];

    let hashes = rest.len() - rest.trim_start_matches('#').len();
    if (1..=6).contains(&hashes) && indent <= 3 && rest[hashes..].starts_with(' ') {
        return (Block::Heading, indent + hashes + 1);
    }
    if let Some(after) = rest
        .strip_prefix(['-', '*', '+'])
        .and_then(|r| r.strip_prefix(' '))
    {
        let done = match after.get(..3) {
            Some("[ ]") => Some(false),
            Some("[x]" | "[X]") => Some(true),
            _ => None,
        };
        return match (done, after.get(3..)) {
            (Some(done), Some("")) => (Block::Check { depth, done }, indent + 5),
            (Some(done), Some(tail)) if tail.starts_with(' ') => {
                (Block::Check { depth, done }, indent + 6)
            }
            _ => (Block::Bullet { depth }, indent + 2),
        };
    }
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if (1..=9).contains(&digits) && rest[digits..].starts_with(". ") {
        let label = rest[..=digits].to_owned();
        return (Block::Numbered { depth, label }, indent + digits + 2);
    }
    (Block::Paragraph, 0)
}

/// What a rolled-up note and the list of notes show.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Summary {
    /// First line with text, without Markdown marks.
    pub title: String,
    /// Second line with text, without Markdown marks.
    pub second: String,
    /// Done and total checklist items, if there are any.
    pub progress: Option<(usize, usize)>,
}

impl fmt::Debug for Summary {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Summary")
            .field("progress", &self.progress)
            .finish_non_exhaustive()
    }
}

pub fn summary(body: &str) -> Summary {
    let mut texts: Vec<String> = Vec::with_capacity(2);
    let (mut done_count, mut total) = (0, 0);
    for range in raw_lines(body) {
        let line = parse_line(body, range);
        if let Block::Check { done, .. } = line.block {
            total += 1;
            done_count += usize::from(done);
        }
        if texts.len() < 2 {
            let content = &body[line.content];
            let cut = content.floor_char_boundary(SUMMARY_LINE_BYTES);
            let plain = inline::plain(content[..cut].trim());
            if !plain.trim().is_empty() {
                texts.push(plain.trim().to_owned());
            }
        }
    }
    let mut texts = texts.into_iter();
    Summary {
        title: texts.next().unwrap_or_default(),
        second: texts.next().unwrap_or_default(),
        progress: (total > 0).then_some((done_count, total)),
    }
}
