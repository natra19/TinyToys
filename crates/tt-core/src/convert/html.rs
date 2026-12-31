//! HTML to plain text and to Markdown. Also used by Desk Notes.
//!
//! The input is untrusted: parsing is linear and the tree depth is capped, so deeply nested
//! markup cannot overflow the stack. Markup can repeat output (a link on every line, padding,
//! indentation), so everything written is charged to a budget.

use super::{ConvertError, MAX_TEXT_BYTES};

mod blocks;
mod budget;
mod dom;
mod escape;
mod inline;
mod list;
mod style;
mod table;

#[cfg(test)]
mod tests;

/// Which text to produce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Plain,
    Markdown,
}

/// Visible text of the HTML, with `\n` line breaks. Fails with [`ConvertError::TooLarge`] if
/// the input or the result is over [`MAX_TEXT_BYTES`](super::MAX_TEXT_BYTES).
pub fn html_to_text(html: &str) -> Result<String, ConvertError> {
    render(html, Mode::Plain)
}

/// GitHub-flavoured Markdown of the HTML, with `\n` line breaks. Only `http`, `https` and
/// `mailto` links stay links, and only up to 4 KB long. Fails like [`html_to_text`].
pub fn html_to_markdown(html: &str) -> Result<String, ConvertError> {
    render(html, Mode::Markdown)
}

fn render(html: &str, mode: Mode) -> Result<String, ConvertError> {
    if html.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    blocks::render(&dom::parse(html), mode)
}
