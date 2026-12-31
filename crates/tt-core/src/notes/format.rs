//! The formatting actions: each works out the changes to the text and where the selection goes.

mod lines;
mod marks;

/// A button of the formatting toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Bold,
    Italic,
    Strikethrough,
    Code,
    Link,
    Heading,
    Bulleted,
    Numbered,
    Checklist,
}

/// Replaces `remove` bytes at `at` with `insert`.
struct Change {
    at: usize,
    remove: usize,
    insert: String,
}

fn change(at: usize, remove: usize, insert: impl Into<String>) -> Change {
    Change {
        at,
        remove,
        insert: insert.into(),
    }
}

/// The new text with its selection as (anchor, cursor).
pub(super) struct Outcome {
    pub text: String,
    pub selection: (usize, usize),
}

/// `selection` is (anchor, cursor), on character boundaries.
pub(super) fn apply(text: &str, selection: (usize, usize), format: Format) -> Outcome {
    match format {
        Format::Heading | Format::Bulleted | Format::Numbered | Format::Checklist => {
            lines::toggle(text, selection, format)
        }
        Format::Link => marks::link(text, selection),
        _ => marks::toggle(text, selection, format),
    }
}

/// Applies changes, which must not overlap, and moves the selection with the text. A start moves
/// past what is inserted at it, an end stays before it; a caret always moves past.
fn finish(text: &str, mut changes: Vec<Change>, selection: (usize, usize)) -> Outcome {
    changes.sort_by_key(|c| c.at);
    let mut joined: Vec<Change> = Vec::with_capacity(changes.len());
    for next in changes {
        match joined.last_mut() {
            Some(last) if last.at == next.at => {
                last.remove += next.remove;
                last.insert.push_str(&next.insert);
            }
            _ => joined.push(next),
        }
    }
    let mut out = String::with_capacity(text.len() + 16);
    let mut done = 0;
    for c in &joined {
        out.push_str(&text[done..c.at]);
        out.push_str(&c.insert);
        done = c.at + c.remove;
    }
    out.push_str(&text[done..]);

    let (anchor, cursor) = selection;
    let map = |position: usize, past: bool| moved(&joined, position, past);
    let selection = if anchor <= cursor {
        (map(anchor, true), map(cursor, anchor == cursor))
    } else {
        (map(anchor, false), map(cursor, true))
    };
    Outcome {
        text: out,
        selection,
    }
}

fn moved(changes: &[Change], position: usize, past: bool) -> usize {
    let (mut added, mut removed) = (0, 0);
    for c in changes {
        if position < c.at {
            break;
        }
        if c.remove > 0 && position < c.at + c.remove {
            let start = c.at + added - removed;
            return if past { start + c.insert.len() } else { start };
        }
        if c.remove == 0 && position == c.at && !past {
            break;
        }
        added += c.insert.len();
        removed += c.remove;
    }
    position + added - removed
}
