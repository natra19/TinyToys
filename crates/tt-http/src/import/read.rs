//! Bytes to text, and JSON or YAML to a value, with limits.

use serde_json::Value;

use super::{ImportError, MAX_INPUT};

/// Deepest nesting of JSON and YAML.
const MAX_DEPTH: usize = 100;
const MAX_NODES: usize = 1_000_000;

/// UTF-8 or, with a byte order mark, UTF-16.
pub(super) fn text(bytes: &[u8]) -> Result<String, ImportError> {
    if bytes.len() > MAX_INPUT {
        return Err(ImportError::TooLarge);
    }
    let text = match encoding_rs::Encoding::for_bom(bytes) {
        Some((encoding, bom)) => encoding
            .decode_without_bom_handling_and_without_replacement(&bytes[bom..])
            .ok_or(ImportError::NotText)?
            .into_owned(),
        None => std::str::from_utf8(bytes)
            .map_err(|_| ImportError::NotText)?
            .to_owned(),
    };
    if text.contains('\0') {
        return Err(ImportError::NotText);
    }
    Ok(text)
}

/// Whether brackets outside strings nest deeper than the limit. No recursion.
fn too_deep(text: &str) -> bool {
    let (mut depth, mut string, mut escaped) = (0usize, false, false);
    for byte in text.bytes() {
        if string {
            (string, escaped) = match byte {
                _ if escaped => (true, false),
                b'\\' => (true, true),
                b'"' => (false, false),
                _ => (true, false),
            };
            continue;
        }
        match byte {
            b'"' => string = true,
            b'[' | b'{' => depth += 1,
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
        if depth > MAX_DEPTH {
            return true;
        }
    }
    false
}

pub(super) fn json(text: &str) -> Result<Value, ImportError> {
    if too_deep(text) {
        return Err(ImportError::Invalid("JSON"));
    }
    serde_json::from_str(text).map_err(|_| ImportError::Invalid("JSON"))
}

/// JSON is read as JSON; anything else as YAML.
pub(super) fn json_or_yaml(text: &str) -> Result<Value, ImportError> {
    if text.trim_start().starts_with('{') {
        return json(text);
    }
    yaml(text)
}

/// The event parser does not recurse, so it can check the depth for the parsers that do.
fn yaml_too_deep(text: &str) -> bool {
    use granit_parser::{Event, Parser};

    let mut depth = 0usize;
    for item in Parser::new_from_str(text) {
        match item {
            Ok((Event::MappingStart { .. } | Event::SequenceStart { .. }, _)) => depth += 1,
            Ok((Event::MappingEnd { .. } | Event::SequenceEnd { .. }, _)) => {
                depth = depth.saturating_sub(1);
            }
            Ok(_) => {}
            // A syntax error, or the scanner's own limit: the reader reports it.
            Err(error) => return error.to_string().contains("recursion limit"),
        }
        if depth > MAX_DEPTH {
            return true;
        }
    }
    false
}

pub(super) fn yaml(text: &str) -> Result<Value, ImportError> {
    if yaml_too_deep(text) {
        return Err(ImportError::Invalid("YAML"));
    }
    // The budget counts replayed aliases too, so neither depth nor size can be multiplied.
    let options = serde_saphyr::options! {
        budget: serde_saphyr::budget! {
            max_depth: MAX_DEPTH,
            max_nodes: MAX_NODES,
            max_events: MAX_NODES * 3,
            max_aliases: 10_000,
            max_anchors: 10_000,
            max_total_scalar_bytes: 64 * 1024 * 1024,
        },
        with_snippet: false,
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|_| ImportError::Invalid("YAML"))
}

/// The text of a scalar; objects, arrays and null give nothing.
pub(super) fn scalar(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Null | Value::Array(_) | Value::Object(_) => String::new(),
    }
}

/// The text under `key`, `""` if absent.
pub(super) fn field(value: &Value, key: &str) -> String {
    value.get(key).map(scalar).unwrap_or_default()
}

/// The elements of an array under `key`, none if absent.
pub(super) fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// The text under `key` without copying it; `""` if it is none.
pub(super) fn text_at<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// About the bytes `value` would take when written, or `None` above `limit`. No recursion and
/// no work beyond the limit.
pub(super) fn size_within(value: &Value, limit: usize) -> Option<usize> {
    let mut size = 0usize;
    let mut pending = vec![value];
    while let Some(value) = pending.pop() {
        size += 8;
        match value {
            Value::String(text) => size += text.len(),
            Value::Array(items) => {
                if items.len() > limit / 8 {
                    return None;
                }
                pending.extend(items);
            }
            Value::Object(object) => {
                if object.len() > limit / 8 {
                    return None;
                }
                for (key, value) in object {
                    size += key.len();
                    pending.push(value);
                }
            }
            Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
        if size > limit {
            return None;
        }
    }
    Some(size)
}

pub(super) fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}
