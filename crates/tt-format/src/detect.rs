//! Which format a text is, in the order of the spec.

use std::sync::atomic::{AtomicBool, Ordering};

use super::json::{Dialect, has_comments, walk};
use super::{MAX_INPUT, guard, toml, yaml};

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Json,
    Jsonc,
    Xml,
    Yaml,
    Toml,
    Sql,
}

impl Format {
    /// The name shown in the dropdown; also safe to log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Format::Json => "JSON",
            Format::Jsonc => "JSONC",
            Format::Xml => "XML",
            Format::Yaml => "YAML",
            Format::Toml => "TOML",
            Format::Sql => "SQL",
        }
    }

    /// The extension of a saved file.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Format::Json => "json",
            Format::Jsonc => "jsonc",
            Format::Xml => "xml",
            Format::Yaml => "yaml",
            Format::Toml => "toml",
            Format::Sql => "sql",
        }
    }
}

#[must_use]
pub fn format_of_extension(extension: &str) -> Option<Format> {
    let format = match extension.to_ascii_lowercase().as_str() {
        "json" => Format::Json,
        "jsonc" => Format::Jsonc,
        "xml" | "svg" | "xaml" | "csproj" | "config" => Format::Xml,
        "yaml" | "yml" => Format::Yaml,
        "toml" => Format::Toml,
        "sql" => Format::Sql,
        _ => return None,
    };
    Some(format)
}

/// The format of `text` from a file with `extension`, or `None` ("Choose a format.").
#[must_use]
pub fn detect(extension: Option<&str>, text: &str) -> Option<Format> {
    detect_cancellable(extension, text, &AtomicBool::new(false))
}

/// Like [`detect`]; `None` once `cancel` is set. A parser call that runs cannot be stopped.
#[must_use]
pub fn detect_cancellable(
    extension: Option<&str>,
    text: &str,
    cancel: &AtomicBool,
) -> Option<Format> {
    if let Some(format) = extension.and_then(format_of_extension) {
        let commented = format == Format::Json && text.len() <= MAX_INPUT && has_comments(text);
        return Some(if commented { Format::Jsonc } else { format });
    }
    if text.len() > MAX_INPUT {
        return None;
    }
    let text = text.trim_start_matches('\u{feff}');
    let found = guard::contained(|| Ok(by_content(text, cancel)));
    found
        .ok()
        .flatten()
        .filter(|_| !cancel.load(Ordering::Relaxed))
}
fn by_content(text: &str, cancel: &AtomicBool) -> Option<Format> {
    let start = text.trim_start();
    if start.is_empty() {
        return None;
    }
    if start.starts_with('<') {
        return Some(Format::Xml);
    }
    let parses = |dialect| walk(text, dialect, cancel, &mut |_| Ok(())).is_ok();
    if parses(Dialect::Json) {
        return Some(Format::Json);
    }
    let commented = has_comments(text);
    if commented && parses(Dialect::Jsonc) {
        return Some(Format::Jsonc);
    }
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    if toml::parses(text, cancel) {
        return Some(Format::Toml);
    }
    let word = start.split(|c: char| !c.is_ascii_alphabetic()).next()?;
    let statements = [
        "select", "insert", "update", "delete", "create", "alter", "drop", "with",
    ];
    // `select:` is a YAML key, not a statement.
    let key = start[word.len()..].starts_with(':');
    if !key && statements.iter().any(|s| word.eq_ignore_ascii_case(s)) {
        return Some(Format::Sql);
    }
    if start.starts_with(['{', '[']) {
        return Some(if commented {
            Format::Jsonc
        } else {
            Format::Json
        });
    }
    yaml::is_collection(text, cancel).then_some(Format::Yaml)
}
