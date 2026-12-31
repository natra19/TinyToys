//! The JSON path subset: `$`, `.name`, `["name"]`, `[n]`.

use thiserror::Error;

use super::json::{self, Document};

/// Longer paths are refused.
pub(super) const MAX_STEPS: usize = 64;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("Not a path: {0}")]
pub struct NotAPath(pub String);

pub(super) fn parse(path: &str) -> Result<Vec<Step>, NotAPath> {
    steps(path.trim()).ok_or_else(|| NotAPath(path.chars().take(100).collect()))
}

fn steps(path: &str) -> Option<Vec<Step>> {
    let mut rest = path.strip_prefix('$')?;
    let mut steps = Vec::new();
    while !rest.is_empty() {
        if steps.len() == MAX_STEPS {
            return None;
        }
        if let Some(after) = rest.strip_prefix('.') {
            let end = after.find(['.', '[']).unwrap_or(after.len());
            let name = &after[..end];
            if name.is_empty() || name.contains([']', '"', '\'', ' ']) {
                return None;
            }
            steps.push(Step::Key(name.to_owned()));
            rest = &after[end..];
        } else {
            let inner = rest.strip_prefix('[')?;
            if inner.starts_with('"') {
                let end = json::string_end(inner.as_bytes(), 0);
                let name = serde_json::from_str(inner.get(..end)?).ok()?;
                steps.push(Step::Key(name));
                rest = inner[end..].strip_prefix(']')?;
            } else {
                let (digits, after) = inner.split_once(']')?;
                if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                steps.push(Step::Index(digits.parse().ok()?));
                rest = after;
            }
        }
    }
    Some(steps)
}

fn write(steps: &[Step]) -> String {
    let mut path = "$".to_owned();
    for step in steps {
        match step {
            Step::Index(index) => path.push_str(&format!("[{index}]")),
            Step::Key(key) => {
                let plain = !key.is_empty()
                    && key
                        .chars()
                        .all(|c| c.is_alphanumeric() || c == '_' || c == '-');
                if plain {
                    path.push('.');
                    path.push_str(key);
                } else {
                    let quoted = serde_json::Value::from(key.as_str()).to_string();
                    path.push_str(&format!("[{quoted}]"));
                }
            }
        }
    }
    path
}

/// The path of the value at a byte offset of a JSON text (on the value or its key), for
/// `Use this value`. `None` for invalid JSON, an offset outside every value or a value nested
/// deeper than a path can name.
pub fn path_at(json: &str, offset: usize) -> Option<String> {
    let document = Document::new(json);
    if !document.is_valid() {
        return None;
    }
    document.steps_at(offset).map(|steps| write(&steps))
}
