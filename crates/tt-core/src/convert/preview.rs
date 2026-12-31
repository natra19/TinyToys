//! The short preview shown in the popup.

use unicode_segmentation::UnicodeSegmentation;

#[cfg(test)]
mod tests;

const MAX_LINES: usize = 6;
const MAX_CHARS: usize = 400;
const ELLIPSIS: char = '…';

/// At most 6 lines and 400 characters of `text`, cut between grapheme clusters, with `\n` line
/// breaks. An ellipsis marks a cut. Reads only the start of long text.
pub fn preview(text: &str) -> String {
    let mut out = String::new();
    let (mut lines, mut chars) = (1, 0);
    for grapheme in text.graphemes(true) {
        let is_break = matches!(grapheme, "\n" | "\r" | "\r\n");
        // Stops counting early, so one huge cluster costs no more than the limit.
        chars += grapheme.chars().take(MAX_CHARS + 1).count();
        lines += usize::from(is_break);
        if chars > MAX_CHARS || lines > MAX_LINES {
            out.truncate(out.trim_end_matches('\n').len());
            out.push(ELLIPSIS);
            break;
        }
        out.push_str(if is_break { "\n" } else { grapheme });
    }
    out
}
