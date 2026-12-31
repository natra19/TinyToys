//! Strict CSV detection: at least 2 rows with the same 2 or more columns.

/// Candidates in the order they are tried; tabs and semicolons are the least likely in prose.
const DELIMITERS: [char; 3] = ['\t', ';', ','];

use super::MAX_ITEMS;
use crate::convert::ConvertError;

type Rows = Vec<Vec<String>>;

/// The rows, or `None` if the text is not a table.
pub(super) fn parse(text: &str) -> Result<Option<Rows>, ConvertError> {
    let (first, rest) = text.split_once(['\r', '\n']).unwrap_or((text, ""));
    if let Some(delimiter) = separator_line(first) {
        return table(rest.trim_start_matches('\n'), delimiter);
    }
    for delimiter in DELIMITERS.into_iter().filter(|d| text.contains(*d)) {
        if let Some(rows) = table(text, delimiter)? {
            return Ok(Some(rows));
        }
    }
    Ok(None)
}

/// The delimiter named by an Excel `sep=` line.
fn separator_line(line: &str) -> Option<char> {
    let (key, value) = line.split_at_checked(4)?;
    let mut chars = value.chars();
    let delimiter = chars.next()?;
    let single = chars.next().is_none() && delimiter != '"';
    (key.eq_ignore_ascii_case("sep=") && single).then_some(delimiter)
}

fn table(text: &str, delimiter: char) -> Result<Option<Rows>, ConvertError> {
    let mut rows: Rows = Vec::new();
    let mut cells = 0;
    let mut rest = text.trim_end_matches(['\r', '\n']);
    while !rest.is_empty() {
        let Some((row, after)) = row(rest, delimiter) else {
            return Ok(None);
        };
        cells += row.len();
        if cells > MAX_ITEMS {
            return Err(ConvertError::TooLarge);
        }
        let width = rows.first().map_or(row.len(), Vec::len);
        if row.len() < 2 || row.len() != width {
            return Ok(None);
        }
        rows.push(row);
        rest = after;
    }
    Ok((rows.len() >= 2).then_some(rows))
}

/// One row and the text after its line break.
fn row(mut text: &str, delimiter: char) -> Option<(Vec<String>, &str)> {
    let mut cells = Vec::new();
    loop {
        let (cell, after) = cell(text, delimiter)?;
        cells.push(cell);
        // Stop one huge line early; the caller rejects it.
        if cells.len() > MAX_ITEMS {
            return Some((cells, ""));
        }
        match after.chars().next() {
            Some(c) if c == delimiter => text = &after[c.len_utf8()..],
            Some('\r') => {
                return Some((cells, after[1..].strip_prefix('\n').unwrap_or(&after[1..])));
            }
            Some('\n') => return Some((cells, &after[1..])),
            None => return Some((cells, after)),
            // Something follows a closing quote.
            Some(_) => return None,
        }
    }
}

/// One cell and the text from its end. `None` for an unterminated quote.
fn cell(text: &str, delimiter: char) -> Option<(String, &str)> {
    let Some(mut rest) = text.strip_prefix('"') else {
        let end = text.find([delimiter, '\r', '\n']).unwrap_or(text.len());
        return Some((text[..end].to_owned(), &text[end..]));
    };
    let mut value = String::new();
    loop {
        let quote = rest.find('"')?;
        value.push_str(&rest[..quote]);
        rest = &rest[quote + 1..];
        match rest.strip_prefix('"') {
            Some(after) => {
                value.push('"');
                rest = after;
            }
            None => return Some((value, rest)),
        }
    }
}
