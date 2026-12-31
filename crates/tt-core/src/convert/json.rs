//! The JSON paste format. First match wins: JSON, XML, CSV, lines.

use serde::de::IgnoredAny;

use super::lines::split_lines;
use super::{ConvertError, MAX_TEXT_BYTES};

mod csv;
mod output;
mod xml;

#[cfg(test)]
mod tests;

/// Every line or cell takes at least 8 bytes of output, so more than this can never fit.
/// Checked while collecting them, to bound memory.
const MAX_ITEMS: usize = MAX_TEXT_BYTES / 8;

/// Converts text to JSON. Valid JSON is returned byte for byte; generated JSON is indented,
/// uses CRLF and keeps every value as a string. Fails with [`ConvertError::TooLarge`] if the
/// input or the result is over [`MAX_TEXT_BYTES`].
pub fn to_json(text: &str) -> Result<String, ConvertError> {
    if text.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    let body = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    if serde_json::from_str::<IgnoredAny>(body).is_ok() {
        return Ok(text.to_owned());
    }
    if let Some(document) = xml::parse(body)? {
        output::pretty(&document)
    } else if let Some(rows) = csv::parse(body)? {
        output::pretty(&rows)
    } else {
        let mut lines: Vec<&str> = split_lines(body).take(MAX_ITEMS + 1).collect();
        if lines.len() > MAX_ITEMS {
            return Err(ConvertError::TooLarge);
        }
        if body.ends_with(['\r', '\n']) {
            lines.pop();
        }
        output::pretty(&lines)
    }
}
