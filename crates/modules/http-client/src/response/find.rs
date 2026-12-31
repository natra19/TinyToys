//! Find in the shown text: case-insensitive, at most 10,000 hits, painted as word marks by the
//! shared viewer.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::viewer::{Cell, Content, Document, Found, Layout, Row, RowSource, Side};

pub(crate) const MAX_HITS: usize = 10_000;

/// A hit: line and byte range in it.
pub(crate) type Hit = (u32, Range<u32>);

fn matches_at(text: &str, needle: &[char]) -> Option<usize> {
    let mut chars = text.char_indices();
    for wanted in needle {
        let (_, found) = chars.next()?;
        if !found.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    Some(chars.next().map_or(text.len(), |(at, _)| at))
}

/// The hits of `needle` in the lines of `document`, and whether there were more than the limit.
pub(crate) fn search(document: &Document, needle: &str, cancel: &AtomicBool) -> (Vec<Hit>, bool) {
    let needle: Vec<char> = needle.chars().collect();
    let mut hits = Vec::new();
    if needle.is_empty() {
        return (hits, false);
    }
    for line in 0..document.line_count() {
        if line % 1024 == 0 && cancel.load(Ordering::Relaxed) {
            break;
        }
        let text = document.line(line);
        let mut at = 0;
        while at < text.len() {
            if let Some(length) = matches_at(&text[at..], &needle) {
                if hits.len() == MAX_HITS {
                    return (hits, true);
                }
                hits.push((line as u32, at as u32..(at + length) as u32));
                at += length;
            } else {
                at += text[at..].chars().next().map_or(1, char::len_utf8);
            }
        }
    }
    (hits, false)
}

/// Every line of a document, the hits painted.
struct Marked {
    lines: usize,
    hits: Arc<Vec<Hit>>,
}

impl RowSource for Marked {
    fn layout(&self) -> Layout {
        Layout::Plain
    }

    fn len(&self) -> usize {
        self.lines
    }

    fn row(&self, index: usize) -> Row {
        let line = index as u32;
        let from = self.hits.partition_point(|hit| hit.0 < line);
        let words = self.hits[from..]
            .iter()
            .take_while(|hit| hit.0 == line)
            .map(|hit| hit.1.clone())
            .collect();
        Row::Text {
            left: Some(Cell {
                side: Side::Left,
                line,
                words,
                ..Cell::default()
            }),
            right: None,
        }
    }

    fn find(&self, _: Side, line: u32) -> Option<Found> {
        Some(Found::Row(
            (line as usize).min(self.lines.saturating_sub(1)),
        ))
    }
}

pub(crate) fn content(document: Document, hits: Arc<Vec<Hit>>) -> Content {
    let rows = Arc::new(Marked {
        lines: document.line_count(),
        hits,
    });
    Content {
        documents: [Some(document), None],
        rows,
    }
}

/// The 0-based character column of a hit, for [`crate::viewer::Viewer::reveal`].
pub(crate) fn column(document: &Document, hit: &Hit) -> usize {
    let line = document.line(hit.0 as usize);
    line.get(..hit.1.start as usize)
        .map_or(0, |before| before.chars().count())
}
