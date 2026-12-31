//! Variables as the window shows them: the marks behind a field, the card, and the editor of an
//! environment or of `Globals`.

pub(crate) mod complete;
pub(crate) mod editor;
pub(crate) mod scope;

#[cfg(test)]
mod tests;

use tt_http::vars::{Origin, Value, references};

use crate::request::prepare::Scope;
use crate::trust::text;

/// One `{{name}}` of a text, for the highlight behind it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Mark<'a> {
    pub(crate) prefix: &'a str,
    pub(crate) text: &'a str,
    pub(crate) name: &'a str,
    pub(crate) missing: bool,
}

/// A value as a list or a card shows it.
pub(crate) fn shown_value(value: &Value) -> String {
    match value {
        Value::Template(plain) | Value::Literal(plain) | Value::Tracked(plain) => {
            text::shown(plain, 200)
        }
        Value::Secret(_) => tt_http::mask::MASK.to_owned(),
        Value::Unavailable | Value::Hidden => "No value on this PC".to_owned(),
    }
}

fn has_value(scope: &Scope, name: &str) -> bool {
    match name.strip_prefix('$') {
        Some(dynamic) => matches!(
            dynamic,
            "uuid" | "guid" | "timestamp" | "isoTimestamp" | "randomInt"
        ),
        None => !matches!(
            scope.variables.places(name).first(),
            None | Some((_, Value::Unavailable))
        ),
    }
}

/// At most this many marks in one field.
const MAX_MARKS: usize = 40;

pub(crate) fn marks<'a>(text: &'a str, scope: &Scope) -> Vec<Mark<'a>> {
    references(text)
        .into_iter()
        .take(MAX_MARKS)
        .map(|reference| Mark {
            prefix: &text[..reference.range.start],
            text: &text[reference.range.clone()],
            missing: !has_value(scope, reference.name),
            name: reference.name,
        })
        .collect()
}

/// The reference the caret at byte `at` is in, else the first one.
pub(crate) fn name_at(text: &str, at: Option<usize>) -> Option<&str> {
    let found = references(text);
    match at {
        Some(at) => found
            .iter()
            .find(|r| r.range.start < at && at < r.range.end)
            .map(|r| r.name),
        None => found.first().map(|r| r.name),
    }
}

/// `Environment: local`, `Folder: books`, `Captured`, …
pub(crate) fn place_name(scope: &Scope, place: &Origin) -> String {
    let title = |id: &str| text::name(scope.names.get(id).map_or(id, String::as_str));
    match place {
        Origin::Captured => "Captured".to_owned(),
        Origin::Environment(id) => format!("Environment: {}", title(id)),
        Origin::Folder(id) => format!("Folder: {}", title(id)),
        Origin::Collection(name) => format!("Collection: {}", text::name(name)),
        Origin::Globals => "Globals".to_owned(),
    }
}

pub(crate) struct Card {
    pub(crate) name: String,
    pub(crate) lines: Vec<String>,
    /// What `Copy value` copies; `None` when there is nothing.
    pub(crate) value: Option<String>,
    pub(crate) secret: bool,
    /// Where `Edit` can go.
    pub(crate) editable: Option<Origin>,
}

pub(crate) fn card(scope: &Scope, name: &str) -> Card {
    let places = scope.variables.places(name);
    let mut lines = Vec::new();
    let (mut value, mut secret, mut editable) = (None, false, None);
    if name.starts_with('$') {
        lines.push("A new value is made for every Send.".to_owned());
    } else if let Some((place, held)) = places.first() {
        lines.push(place_name(scope, place));
        lines.push(shown_value(held));
        match held {
            Value::Template(plain) | Value::Literal(plain) | Value::Tracked(plain) => {
                value = Some(plain.clone());
            }
            Value::Secret(hidden) => {
                value = Some(hidden.clone());
                secret = true;
            }
            Value::Unavailable | Value::Hidden => {}
        }
        if let Some((other, _)) = places.get(1) {
            let other = match other {
                Origin::Collection(_) => "the collection".to_owned(),
                Origin::Globals => "Globals".to_owned(),
                other => place_name(scope, other),
            };
            let winner = match place {
                Origin::Captured => "the captured value",
                Origin::Environment(_) => "the environment",
                Origin::Folder(_) => "the folder",
                Origin::Collection(_) => "the collection",
                Origin::Globals => "Globals",
            };
            lines.push(format!("Also set in {other}; {winner} wins."));
        }
        if !matches!(place, Origin::Captured) {
            editable = Some(place.clone());
        }
    } else {
        lines.push("No value".to_owned());
    }
    Card {
        name: text::name(name),
        lines,
        value,
        secret,
        editable,
    }
}
