//! Line endings, the byte order mark and how strings are written.

use toml_edit::Value;

use super::FileError;

/// What a file looked like, to be restored on save.
#[derive(Clone, Copy, Default)]
pub(crate) struct Style {
    crlf: bool,
    bom: bool,
}

const BOM: &str = "\u{feff}";

/// The text with LF endings.
pub(crate) fn decode(bytes: &[u8]) -> Result<(String, Style), FileError> {
    let text = std::str::from_utf8(bytes).map_err(|_| FileError::Unreadable)?;
    let (text, bom) = match text.strip_prefix(BOM) {
        Some(rest) => (rest, true),
        None => (text, false),
    };
    let crlf = text.contains("\r\n");
    let text = if crlf {
        text.replace("\r\n", "\n")
    } else {
        text.to_owned()
    };
    Ok((text, Style { crlf, bom }))
}

pub(crate) fn encode(text: String, style: Style) -> Vec<u8> {
    let text = if style.crlf {
        text.replace('\n', "\r\n")
    } else {
        text
    };
    let mut bytes = Vec::with_capacity(text.len() + 3);
    if style.bom {
        bytes.extend_from_slice(BOM.as_bytes());
    }
    bytes.extend_from_slice(text.as_bytes());
    bytes
}

/// A string value: `'''` for several lines when possible, else `"""`; CR is always `\r`.
pub(crate) fn string(text: &str) -> Value {
    if !text.contains(['\n', '\r']) {
        return Value::from(text);
    }
    let literal = !text.contains("'''")
        && !text.ends_with('\'')
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t');
    let repr = if literal {
        format!("'''\n{text}'''")
    } else {
        format!("\"\"\"\n{}\"\"\"", escaped(text))
    };
    match repr.parse::<Value>() {
        Ok(value) if value.as_str() == Some(text) => value,
        // Always correct, only less readable.
        _ => Value::from(text),
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\r' => out.push_str("\\r"),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", u32::from(c))),
            c => out.push(c),
        }
    }
    out
}
