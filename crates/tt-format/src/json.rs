//! JSON and JSONC on the source tokens. Nothing goes through a value type on the way to the
//! formatted text, so number text, escapes, key order, duplicate keys and comments survive.
//!
//! "Compare as JSON" builds on [`parse`]:
//!
//! - `parse(text) -> Result<Value, Error>` accepts JSONC (comments and trailing commas are
//!   dropped). Errors are `Error::Syntax` (line and character column), `Error::TooDeep(500)`,
//!   `Error::InputTooLarge` or `Error::Cancelled`.
//! - [`Value::Object`] holds [`Member`]s in source order, duplicates included.
//! - [`Value::Number`] is the source text; [`Value::String`] and keys are unescaped. An
//!   unpaired `\uXXXX` surrogate, which no `String` can hold, is U+0000 and `uXXXX` in lower
//!   case, and U+0000 itself is doubled, so that it differs from the text `\uXXXX`.

mod duplicates;
mod lexer;
mod parser;
mod write;

#[cfg(test)]
mod tests;

pub use duplicates::{Duplicate, Duplicates, MAX_LISTED_DUPLICATES};

pub(crate) use duplicates::find_duplicates;
pub(crate) use lexer::{Kind, error_at, identity, unescape};
pub(crate) use parser::{Dialect, Event, walk};
pub(crate) use write::{has_comments, write};

use std::sync::atomic::AtomicBool;

use super::{Error, MAX_INPUT};

/// A parsed JSON value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    /// As written in the source.
    Number(Box<str>),
    /// Unescaped.
    String(String),
    Array(Vec<Value>),
    Object(Vec<Member>),
}

/// One member of an object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    /// Unescaped.
    pub key: String,
    pub value: Value,
}

/// Parses JSONC. See the module documentation.
///
/// # Errors
/// Invalid input, a limit, or a set `cancel` flag.
pub fn parse(text: &str, cancel: &AtomicBool) -> Result<Value, Error> {
    if text.len() > MAX_INPUT {
        return Err(Error::InputTooLarge);
    }
    let mut builder = Builder::default();
    walk(text, Dialect::Jsonc, cancel, &mut |event| {
        builder.accept(text, event);
        Ok(())
    })?;
    Ok(builder.root.unwrap_or(Value::Null))
}

/// Collects the events of [`walk`]; the stack replaces recursion.
#[derive(Default)]
struct Builder {
    open: Vec<(Value, String)>,
    key: String,
    root: Option<Value>,
}

impl Builder {
    fn accept(&mut self, text: &str, event: Event) {
        match event {
            Event::Key(token) => self.key = identity(token.text(text)),
            Event::Open(token) => {
                let empty = match token.kind {
                    Kind::OpenObject => Value::Object(Vec::new()),
                    _ => Value::Array(Vec::new()),
                };
                self.open.push((empty, std::mem::take(&mut self.key)));
            }
            Event::Close(_) => {
                if let Some((value, key)) = self.open.pop() {
                    self.key = key;
                    self.add(value);
                }
            }
            Event::Scalar(token) => {
                let source = token.text(text);
                let value = match token.kind {
                    Kind::String => Value::String(identity(source)),
                    Kind::Number => Value::Number(source.into()),
                    Kind::True => Value::Bool(true),
                    Kind::False => Value::Bool(false),
                    _ => Value::Null,
                };
                self.add(value);
            }
        }
    }

    fn add(&mut self, value: Value) {
        match self.open.last_mut() {
            Some((Value::Array(items), _)) => items.push(value),
            Some((Value::Object(members), _)) => members.push(Member {
                key: std::mem::take(&mut self.key),
                value,
            }),
            _ => self.root = Some(value),
        }
    }
}
