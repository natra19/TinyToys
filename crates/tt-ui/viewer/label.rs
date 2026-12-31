//! The accessible names of the rows.

use super::source::{Cell, Content, Layout, Mark};

/// The longest line text in an accessible name, in characters.
const LABEL_CHARS: usize = 500;

pub(super) fn cut(text: &str) -> &str {
    text.char_indices()
        .nth(LABEL_CHARS)
        .map_or(text, |(at, _)| &text[..at])
}

pub(super) fn label(content: &Content, left: Option<&Cell>, right: Option<&Cell>) -> String {
    let layout = content.rows.layout();
    let line = |c: &Cell| format!("line {}: {}", c.line + 1, cut(content.line(c)));
    let first = left.or(right);
    let Some(first) = first else {
        return String::new();
    };
    let kind = match first.mark {
        Mark::Context => return format!("Line {}: {}", first.line + 1, cut(content.line(first))),
        Mark::Added => "Added",
        Mark::Removed => "Removed",
        Mark::Changed if layout == Layout::Unified && left.is_none() => "Added",
        Mark::Changed if layout == Layout::Unified => "Removed",
        Mark::Changed => "Changed",
    };
    let mut label = format!("{kind}.");
    if let Some(cell) = left {
        label += &format!(" Left {}", line(cell));
    }
    if let Some(cell) = right {
        let stop = if left.is_some() { "." } else { "" };
        label += &format!("{stop} Right {}", line(cell));
    }
    label
}

/// `1200000` as `1,200,000`.
pub(super) fn thousands(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
