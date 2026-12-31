//! What one string or list of a file may be, and how a value goes into a URL. Longer content
//! is refused and reported, never cut: a cut URL or credential would mean something else.

use super::report::Report;
use crate::vars;

pub(super) const MAX_NAME: usize = 200;
pub(super) const MAX_METHOD: usize = 64;
// What collection files may hold: an import stays within it.
pub(super) use crate::store::limits::{MAX_FIELD, MAX_ROWS, MAX_URL, MAX_VALUE};
/// Variables read for one level.
pub(super) const MAX_VARIABLES: usize = 2_000;
/// Files of one form row, and path parameters of one request.
pub(super) const MAX_FILES: usize = 100;

/// A name cut to its length; the rest of a longer one is not looked at.
pub(super) fn short(text: &str) -> String {
    text.chars().take(MAX_NAME).collect()
}

/// `folder/name`, bounded, for the `Where` column.
pub(super) fn join(at: &str, name: &str) -> String {
    at.chars().chain(name.chars()).take(2 * MAX_NAME).collect()
}

/// A copy of `text` if it may be that long and the budget allows; else it is reported.
pub(super) fn take(text: &str, max: usize, at: &str, what: &str, report: &mut Report) -> String {
    if text.len() > max {
        report.add(at, format!("a very long {what}"));
        String::new()
    } else if report.charge(text.len()) {
        text.to_owned()
    } else {
        String::new()
    }
}

/// Where a value is inserted.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Part {
    Segment,
    QueryName,
    QueryValue,
}

/// Percent-encodes what would end the part it is inserted into. `{{name}}` stays a reference.
pub(super) fn encode(text: &str, part: Part) -> String {
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for reference in vars::references(text) {
        escape(&text[done..reference.range.start], part, &mut out);
        out.push_str(&text[reference.range.clone()]);
        done = reference.range.end;
    }
    escape(&text[done..], part, &mut out);
    // `.` and `..` would be resolved away with the segment before them.
    if part == Part::Segment && (out == "." || out == "..") {
        out = out.replace('.', "%2E");
    }
    out
}

fn escape(text: &str, part: Part, out: &mut String) {
    for c in text.chars() {
        let ends = match c {
            '#' | '%' | ' ' => true,
            '/' | '?' | '\\' => part == Part::Segment,
            '&' | '+' => part != Part::Segment,
            '=' => part == Part::QueryName,
            c => c.is_control(),
        };
        if ends {
            let mut bytes = [0; 4];
            for byte in c.encode_utf8(&mut bytes).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(c);
        }
    }
}

/// Replaces each `:name` segment of the path of `url` that `value` knows, in one pass over
/// `url`: inserted text is never looked at again. `None` if the result is too long.
pub(super) fn fill_segments(
    url: &str,
    mut value: impl FnMut(&str) -> Option<String>,
) -> Option<String> {
    if url.len() > MAX_URL {
        return None;
    }
    let end = url.find(['?', '#']).unwrap_or(url.len());
    let (path, rest) = url.split_at(end);
    let start = path.find("://").map_or(0, |at| at + 3);
    let host = path[start..].find('/').map_or(path.len(), |at| start + at);
    let mut out = path[..host].to_owned();
    for (at, segment) in path[host..].split('/').enumerate() {
        if at > 0 {
            out.push('/');
        }
        match segment.strip_prefix(':').and_then(&mut value) {
            Some(value) => out.push_str(&value),
            None => out.push_str(segment),
        }
        if out.len() > MAX_URL {
            return None;
        }
    }
    out.push_str(rest);
    (out.len() <= MAX_URL).then_some(out)
}

/// A path parameter as a segment: its value, or a variable of its name.
pub(super) fn path_value(name: &str, value: &str) -> String {
    if value.is_empty() {
        format!("{{{{{name}}}}}")
    } else {
        encode(value, Part::Segment)
    }
}

/// Whether `name` can be written `{{name}}` and is nothing else in a file.
pub(crate) fn is_variable_name(name: &str) -> bool {
    !name.starts_with('$')
        && name.len() <= 4 * MAX_NAME
        && vars::references(&format!("{{{{{name}}}}}"))
            .first()
            .is_some_and(|reference| reference.name == name)
}

/// An RFC 9110 token.
pub(crate) fn is_token(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b))
}
