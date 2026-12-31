//! Completing a variable while `{{` is typed: where the open one starts, what to offer and what
//! picking one writes.

use tt_http::vars::{Value, references};

use super::{has_value, place_name, shown_value};
use crate::request::prepare::Scope;
use crate::trust::text;

/// At most this many variables are offered.
const MAX_ENTRIES: usize = 50;
const DYNAMIC: [&str; 4] = ["$uuid", "$timestamp", "$isoTimestamp", "$randomInt"];

/// The `{{` before the caret that is not closed yet.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Open<'a> {
    /// The byte of its first brace.
    pub(crate) start: usize,
    /// What was typed of the name.
    pub(crate) partial: &'a str,
}

pub(crate) fn open_at(value: &str, caret: usize) -> Option<Open<'_>> {
    let before = value.get(..caret)?;
    let start = before.rfind("{{")?;
    // `\{{` is sent as it is
    let escapes = before[..start].len() - before[..start].trim_end_matches('\\').len();
    if escapes % 2 == 1 {
        return None;
    }
    let partial = before[start + 2..].trim_start_matches(' ');
    let in_name = |c: char| c.is_ascii_alphanumeric() || "_.-$".contains(c);
    partial
        .chars()
        .all(in_name)
        .then_some(Open { start, partial })
}

/// Whether a field may hold a `{{name}}` that is filled in: not a name, a search or a filter.
pub(crate) fn takes_variables(key: &str) -> bool {
    match key.split_once(':') {
        None => matches!(
            key,
            "url" | "body" | "gql-vars" | "auth-name" | "auth-secret" | "file-path"
        ),
        Some(("params" | "headers" | "set-headers" | "auth-x", _)) => true,
        Some(("form" | "env" | "set", cell)) => cell.ends_with(":value"),
        Some(_) => false,
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Variable {
        name: String,
        /// Dots for a secret.
        value: String,
        from: String,
    },
    /// `Create variable "x"`.
    Create(String),
}

/// Whether `{{name}}` reads as a variable.
fn is_name(name: &str) -> bool {
    let braced = format!("{{{{{name}}}}}");
    matches!(references(&braced).as_slice(), [only] if only.name == name)
}

/// The variables whose name holds `partial`, those that begin with it first, then the entry
/// that creates it.
pub(crate) fn entries(scope: &Scope, partial: &str) -> Vec<Entry> {
    let wanted = partial.to_ascii_lowercase();
    let mut names: Vec<(bool, String, &str)> = scope
        .variables
        .names()
        .chain(DYNAMIC.into_iter().filter(|_| partial.starts_with('$')))
        .filter(|name| name.starts_with('$') || is_name(name))
        .filter_map(|name| {
            let lower = name.to_ascii_lowercase();
            let at = lower.find(&wanted)?;
            Some((at != 0, lower, name))
        })
        .collect();
    names.sort_unstable();
    let mut entries: Vec<Entry> = names
        .into_iter()
        .take(MAX_ENTRIES)
        .map(|(_, _, name)| entry(scope, name))
        .collect();
    if !partial.is_empty()
        && !partial.starts_with('$')
        && is_name(partial)
        && !has_value(scope, partial)
    {
        entries.push(Entry::Create(partial.to_owned()));
    }
    entries
}

fn entry(scope: &Scope, name: &str) -> Entry {
    let (value, from) = match scope.variables.places(name).first() {
        None => ("A new value for every Send".to_owned(), String::new()),
        Some((place, held)) => {
            let value = match held {
                Value::Unavailable | Value::Hidden => "No value on this PC".to_owned(),
                held => shown_value(held),
            };
            (value, place_name(scope, place))
        }
    };
    Entry::Variable {
        name: text::name(name),
        value,
        from,
    }
}

/// `{{name}}` in the place of the open one, and the byte the caret goes to.
pub(crate) fn insert(value: &str, start: usize, caret: usize, name: &str) -> (String, usize) {
    let rest = value.get(caret..).unwrap_or_default();
    // the braces that may be there already are not doubled
    let rest = rest.strip_prefix("}}").unwrap_or(rest);
    let mut out = value.get(..start).unwrap_or_default().to_owned();
    out.push_str("{{");
    out.push_str(name);
    out.push_str("}}");
    let at = out.len();
    out.push_str(rest);
    (out, at)
}

#[cfg(test)]
mod tests {
    use tt_http::vars::Origin;

    use super::*;

    fn open(value: &str) -> Option<(usize, &str)> {
        open_at(value, value.len()).map(|o| (o.start, o.partial))
    }

    #[test]
    fn finds_the_open_braces_before_the_caret() {
        assert_eq!(open("{{"), Some((0, "")));
        assert_eq!(open("https://{{ ba"), Some((8, "ba")));
        assert_eq!(open("{{a}}/{{b"), Some((6, "b")));
        assert_eq!(open("{{a}}"), None);
        assert_eq!(open("{{a}}/x"), None);
        assert_eq!(open("a { b"), None);
        assert_eq!(open(r"\{{ba"), None);
        assert_eq!(open(r"\\{{ba"), Some((2, "ba")));
        assert_eq!(open_at("{{ba}}", 4).map(|o| o.partial), Some("ba"));
        assert_eq!(open_at("é", 1), None);
    }

    #[test]
    fn inserts_the_name_and_its_closing_braces_once() {
        assert_eq!(
            insert("{{ba/users", 0, 4, "base"),
            ("{{base}}/users".into(), 8)
        );
        assert_eq!(
            insert("x {{ba}} y", 2, 6, "base"),
            ("x {{base}} y".into(), 10)
        );
        assert_eq!(insert("{{", 0, 2, "a"), ("{{a}}".into(), 5));
    }

    #[test]
    fn only_fields_that_are_filled_in_take_variables() {
        for key in ["url", "params:0:name", "headers:2:value", "env:1:value"] {
            assert!(takes_variables(key), "{key}");
        }
        for key in ["search", "form-name", "env:1:name", "capture:0:variable"] {
            assert!(!takes_variables(key), "{key}");
        }
    }

    #[test]
    fn offers_matches_first_by_start_and_creating_what_is_not_there() {
        let mut scope = Scope::default();
        let value = |v: &str| Value::Template(v.to_owned());
        for (name, held) in [
            ("database", value("pg")),
            ("base_url", value("https://a.test")),
            ("token", Value::Secret("s3cret".to_owned())),
        ] {
            scope.variables.insert(Origin::Globals, name, held);
        }
        let names = |partial: &str| -> Vec<String> {
            entries(&scope, partial)
                .into_iter()
                .map(|e| match e {
                    Entry::Variable { name, .. } => name,
                    Entry::Create(name) => format!("+{name}"),
                })
                .collect()
        };
        assert_eq!(names("ba"), ["base_url", "database", "+ba"]);
        assert_eq!(names("BASE_URL"), ["base_url", "+BASE_URL"]);
        assert_eq!(names("base_url"), ["base_url"]);
        assert_eq!(names(""), ["base_url", "database", "token"]);
        assert_eq!(names("$time"), ["$timestamp"]);
        assert_eq!(names("zz"), ["+zz"]);
        let Some(Entry::Variable { value, from, .. }) = entries(&scope, "tok").into_iter().next()
        else {
            panic!("a variable");
        };
        assert_eq!((value.as_str(), from.as_str()), ("••••••••", "Globals"));
    }
}
