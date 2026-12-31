//! "Compare as JSON": both sides are rewritten with sorted keys, one value per line, and the
//! text diff then runs over that.

use std::fmt::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use super::{DiffError, MAX_LINES, Side};
use tt_format::json::{Value, parse};
use tt_format::{Error, MAX_OUTPUT};

/// The text to compare and show for one side, and how many duplicate keys it has.
pub(super) fn canonical(
    text: &str,
    side: Side,
    cancel: &AtomicBool,
) -> Result<(Arc<String>, usize), DiffError> {
    let parsed =
        catch_unwind(AssertUnwindSafe(|| parse(text, cancel))).unwrap_or(Err(Error::Crashed));
    let mut value = parsed.map_err(|error| match error {
        Error::Syntax(error) => DiffError::Json { side, error },
        Error::Cancelled => DiffError::Cancelled,
        other => DiffError::Format(other),
    })?;
    let mut writer = Writer::default();
    writer.value(&mut value, 0)?;
    Ok((Arc::new(writer.out), writer.duplicates))
}

#[derive(Default)]
struct Writer {
    out: String,
    /// Line breaks written so far.
    lines: usize,
    duplicates: usize,
}

impl Writer {
    /// Recursion is safe: [`parse`] limits the depth.
    fn value(&mut self, value: &mut Value, depth: usize) -> Result<(), DiffError> {
        match value {
            Value::Null => self.out.push_str("null"),
            Value::Bool(true) => self.out.push_str("true"),
            Value::Bool(false) => self.out.push_str("false"),
            Value::Number(number) => self.out.push_str(number),
            Value::String(text) => self.string(text),
            Value::Array(items) if items.is_empty() => self.out.push_str("[]"),
            Value::Object(members) if members.is_empty() => self.out.push_str("{}"),
            Value::Array(items) => {
                self.out.push('[');
                for (index, item) in items.iter_mut().enumerate() {
                    self.next(index, depth + 1)?;
                    self.value(item, depth + 1)?;
                }
                self.line(depth)?;
                self.out.push(']');
            }
            Value::Object(members) => {
                // stable: duplicates keep their order; byte order is code point order
                members.sort_by(|a, b| a.key.cmp(&b.key));
                self.duplicates += members.windows(2).filter(|w| w[0].key == w[1].key).count();
                self.out.push('{');
                for (index, member) in members.iter_mut().enumerate() {
                    self.next(index, depth + 1)?;
                    self.string(&member.key);
                    self.out.push_str(": ");
                    self.value(&mut member.value, depth + 1)?;
                }
                self.line(depth)?;
                self.out.push('}');
            }
        }
        Ok(())
    }

    fn next(&mut self, index: usize, depth: usize) -> Result<(), DiffError> {
        if index > 0 {
            self.out.push(',');
        }
        self.line(depth)
    }

    /// Stops as soon as the result could not be compared anyway.
    fn line(&mut self, depth: usize) -> Result<(), DiffError> {
        self.lines += 1;
        if self.lines >= MAX_LINES {
            return Err(DiffError::TooManyLines);
        }
        if self.out.len() > MAX_OUTPUT {
            return Err(DiffError::Format(Error::OutputTooLarge));
        }
        self.out.push('\n');
        self.out.extend(std::iter::repeat_n("  ", depth));
        Ok(())
    }

    /// Only what JSON requires is escaped.
    fn string(&mut self, text: &str) {
        self.out.push('"');
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            match c {
                // as `json::identity` marks them: U+0000 doubled, or an unpaired surrogate
                '\0' => match chars.next() {
                    Some('u') => {
                        self.out.push_str("\\u");
                        self.out.extend(chars.by_ref().take(4));
                    }
                    _ => self.out.push_str("\\u0000"),
                },
                '"' => self.out.push_str("\\\""),
                '\\' => self.out.push_str("\\\\"),
                '\n' => self.out.push_str("\\n"),
                '\r' => self.out.push_str("\\r"),
                '\t' => self.out.push_str("\\t"),
                '\u{8}' => self.out.push_str("\\b"),
                '\u{c}' => self.out.push_str("\\f"),
                '\u{1}'..='\u{1f}' => {
                    // writing to a String cannot fail
                    let _ = write!(self.out, "\\u{:04x}", u32::from(c));
                }
                _ => self.out.push(c),
            }
        }
        self.out.push('"');
    }
}
