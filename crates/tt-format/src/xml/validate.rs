//! Validation with `roxmltree`, which rejects any DTD: nothing is fetched or expanded.

use roxmltree::{Document, ParsingOptions};

use crate::json::error_at;
use crate::{Error, Position, SyntaxError, position};

fn checked_options<'a>() -> ParsingOptions<'a> {
    ParsingOptions {
        nodes_limit: tt_core::xml_guard::MAX_NODES,
        ..ParsingOptions::default()
    }
}

/// Parses text that has passed [`super::scan`], which checked depth and attributes.
///
/// The document is of `text` without leading whitespace; see [`leading`].
pub(crate) fn parse_document(text: &str) -> Result<Document<'_>, Error> {
    // An XML declaration may not have anything before it.
    let body = text.trim_start();
    Document::parse_with_options(body, checked_options()).map_err(|error| match error {
        roxmltree::Error::NodesLimitReached => Error::TooManyItems,
        roxmltree::Error::DtdDetected => Error::Doctype,
        other => {
            let at = other.pos();
            let message = other.to_string();
            let suffix = format!(" at {}:{}", at.row, at.col);
            let reason = message.strip_suffix(&suffix).unwrap_or(&message);
            syntax(text, body, at.row, at.col, reason)
        }
    })
}

/// Maps a position in the trimmed `body` to one in `text`.
fn syntax(text: &str, body: &str, row: u32, column: u32, reason: &str) -> Error {
    let lead = text.len() - body.len();
    if lead > text.len() {
        return error_at(text, text.len(), reason);
    }
    let start = position(text, lead);
    let (row, column) = (row as usize, column as usize);
    let first = row == 1;
    Error::Syntax(SyntaxError {
        at: Position {
            line: start.line + row - 1,
            column: if first {
                start.column + column - 1
            } else {
                column
            },
        },
        reason: reason.to_owned(),
    })
}
