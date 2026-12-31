//! Walking a JSON text without building values, so that numbers keep their digits and objects
//! their order. No recursion: depth costs no stack.

use serde::de::IgnoredAny;

use super::path::{MAX_STEPS, Step};

pub(super) struct Document<'a> {
    text: &'a str,
    /// Bytes of a byte order mark left out of `text`.
    mark: usize,
    valid: bool,
}

/// One member of an object or array.
struct Member {
    step: Step,
    /// Where its key, or without one its value, begins.
    start: usize,
    value: usize,
    end: usize,
}

/// After the closing quote of the string that opens at `at`; the length if there is none.
pub(super) fn string_end(bytes: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn skip_space(bytes: &[u8], mut at: usize) -> usize {
    while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
        at += 1;
    }
    at
}

fn value_end(bytes: &[u8], at: usize) -> usize {
    let mut i = at;
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i = string_end(bytes, i);
                if depth == 0 {
                    return i;
                }
                continue;
            }
            b'{' | b'[' => depth += 1,
            b'}' | b']' if depth == 0 => return i,
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            byte if depth == 0 && (byte == b',' || byte.is_ascii_whitespace()) => return i,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

impl<'a> Document<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        let body = text.strip_prefix('\u{feff}').unwrap_or(text);
        let valid = serde_json::from_str::<IgnoredAny>(body).is_ok();
        Self {
            text: body,
            mark: text.len() - body.len(),
            valid,
        }
    }

    pub(super) fn is_valid(&self) -> bool {
        self.valid
    }

    /// Calls `found` with each member of the container at `at`; does nothing for a scalar.
    fn members(&self, at: usize, mut found: impl FnMut(Member)) {
        let bytes = self.text.as_bytes();
        let close = match bytes.get(at) {
            Some(b'{') => b'}',
            Some(b'[') => b']',
            _ => return,
        };
        let mut i = skip_space(bytes, at + 1);
        let mut index = 0;
        while bytes.get(i).is_some_and(|&b| b != close) {
            let start = i;
            let step = if close == b'}' {
                let end = string_end(bytes, i);
                let key = serde_json::from_str(&self.text[i..end]).unwrap_or_default();
                // Over the colon.
                i = skip_space(bytes, skip_space(bytes, end) + 1);
                Step::Key(key)
            } else {
                Step::Index(index)
            };
            let end = value_end(bytes, i);
            found(Member {
                step,
                start,
                value: i,
                end,
            });
            index += 1;
            i = skip_space(bytes, end);
            if bytes.get(i) == Some(&b',') {
                i = skip_space(bytes, i + 1);
            }
        }
    }

    fn root(&self) -> usize {
        skip_space(self.text.as_bytes(), 0)
    }

    /// The value at the path: a string unescaped, a number, boolean or null as written, an
    /// object or array as compact JSON. A repeated key counts the last time, as in JavaScript.
    /// A result over `limit` bytes may be cut to just over it.
    pub(super) fn value(&self, steps: &[Step], limit: usize) -> Option<String> {
        let mut at = self.root();
        for wanted in steps {
            let mut next = None;
            self.members(at, |member| {
                if member.step == *wanted {
                    next = Some(member.value);
                }
            });
            at = next?;
        }
        let end = value_end(self.text.as_bytes(), at);
        let raw = &self.text[at..end];
        match raw.as_bytes().first()? {
            b'"' => serde_json::from_str(raw).ok(),
            b'{' | b'[' => Some(compact(raw, limit)),
            _ => Some(raw.to_owned()),
        }
    }

    /// `offset` counts in the text given to [`Document::new`].
    pub(super) fn steps_at(&self, offset: usize) -> Option<Vec<Step>> {
        let offset = offset.checked_sub(self.mark)?;
        let mut at = self.root();
        if offset < at || offset >= value_end(self.text.as_bytes(), at) {
            return None;
        }
        let mut steps = Vec::new();
        loop {
            let mut inside = None;
            self.members(at, |member| {
                if (member.start..member.end).contains(&offset) {
                    inside = Some((member.step, member.value));
                }
            });
            let Some((step, value)) = inside else {
                return Some(steps);
            };
            if steps.len() == MAX_STEPS {
                return None;
            }
            steps.push(step);
            at = value;
        }
    }
}

/// Without the white space outside strings.
fn compact(raw: &str, limit: usize) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::new();
    let mut i = 0;
    while i < bytes.len() && out.len() <= limit {
        let end = match bytes[i] {
            b'"' => string_end(bytes, i),
            byte if byte.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            // Outside strings valid JSON is ASCII.
            _ => i + 1,
        };
        out.push_str(raw.get(i..end).unwrap_or_default());
        i = end;
    }
    out
}
