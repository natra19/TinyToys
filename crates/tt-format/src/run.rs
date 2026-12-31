//! Validate and format one input.

use std::sync::atomic::{AtomicBool, Ordering};

use super::json::{self, Dialect, Duplicates};
use super::{Error, Format, MAX_INPUT, MAX_OUTPUT, guard, sql, toml, xml, yaml};

/// Indent of the formatted text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Indent {
    #[default]
    Two,
    Four,
    /// YAML has no tabs and uses two spaces.
    Tab,
}

impl Indent {
    #[must_use]
    pub fn unit(self) -> &'static str {
        match self {
            Indent::Two => "  ",
            Indent::Four => "    ",
            Indent::Tab => "\t",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Beautify,
    Minify,
}

#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub format: Format,
    pub text: &'a str,
    pub style: Style,
    pub indent: Indent,
}

/// Something to say next to a result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// JSON and JSONC only, never empty.
    Duplicates(Duplicates),
    /// XML with a DOCTYPE: formatted but not validated. A warning.
    Doctype,
    SqlNotChecked,
}

impl Note {
    /// The status text of the spec.
    #[must_use]
    pub fn message(&self) -> String {
        match self {
            Note::Duplicates(found) if found.count == 1 => "1 duplicate key".to_owned(),
            Note::Duplicates(found) => format!("{} duplicate keys", found.count),
            Note::Doctype => Error::Doctype.to_string(),
            Note::SqlNotChecked => "SQL is not checked.".to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Formatted {
    pub text: String,
    pub note: Option<Note>,
}

/// Validates the input and rewrites its layout.
///
/// # Errors
/// Invalid input, a limit, an unsupported style, a crash inside a parser, or a set `cancel`.
pub fn run(request: &Request<'_>, cancel: &AtomicBool) -> Result<Formatted, Error> {
    if request.text.len() > MAX_INPUT {
        return Err(Error::InputTooLarge);
    }
    // A byte order mark is encoding, not content. Parsers skip one more, so all go.
    let text = request.text.trim_start_matches('\u{feff}');
    let request = Request { text, ..*request };
    // Parsers can panic on input nobody foresaw.
    let result = guard::contained(|| dispatch(&request, cancel));
    if cancel.load(Ordering::Relaxed) {
        return Err(Error::Cancelled);
    }
    // The writers of the outside formatters have no limit of their own.
    match result {
        Ok(done) if done.text.len() > MAX_OUTPUT => Err(Error::OutputTooLarge),
        other => other,
    }
}

fn dispatch(request: &Request<'_>, cancel: &AtomicBool) -> Result<Formatted, Error> {
    let Request {
        format,
        text,
        style,
        indent,
    } = *request;
    let minify = style == Style::Minify;
    let line_break = guard::line_break(text);
    let plain = |text| Formatted { text, note: None };
    match format {
        Format::Json | Format::Jsonc => {
            let dialect = match format {
                Format::Jsonc => Dialect::Jsonc,
                _ => Dialect::Json,
            };
            let found = json::find_duplicates(text, dialect, cancel)?;
            let unit = (!minify).then(|| indent.unit());
            let text = json::write(text, unit, line_break, cancel)?;
            let note = (found.count > 0).then_some(Note::Duplicates(found));
            Ok(Formatted { text, note })
        }
        Format::Xml => {
            let unit = (!minify).then(|| indent.unit());
            let (text, doctype) = xml::format(text, unit, line_break, cancel)?;
            let note = doctype.then_some(Note::Doctype);
            Ok(Formatted { text, note })
        }
        Format::Yaml | Format::Toml | Format::Sql if minify => Err(Error::NoMinify),
        Format::Yaml => yaml::format(text, indent, cancel).map(plain),
        Format::Toml => toml::format(text, indent, cancel).map(plain),
        Format::Sql => sql::format(text, indent, cancel).map(|text| Formatted {
            text,
            note: Some(Note::SqlNotChecked),
        }),
    }
}
