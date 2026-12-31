//! YAML: validated with `serde-saphyr`, formatted with `pretty_yaml`, and the result compared
//! event by event with the source.

mod events;
mod quotes;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};

use pretty_yaml::config::{FormatOptions, LineBreak};
use serde::de::IgnoredAny;

use super::json::error_at;
use super::{Error, Indent, MAX_DEPTH, MAX_YAML, Position, SyntaxError, guard};

/// Most nodes of a document, and most events replayed for aliases.
const MAX_NODES: usize = 1_000_000;

pub(crate) fn format(text: &str, indent: Indent, cancel: &AtomicBool) -> Result<String, Error> {
    let stop = || {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        Ok(())
    };
    if text.len() > MAX_YAML {
        return Err(Error::YamlTooLarge);
    }
    validate(text, cancel)?;
    events::check_output(text, if indent == Indent::Four { 4 } else { 2 }, cancel)?;
    stop()?;
    let mut options = FormatOptions::default();
    options.layout.indent_width = if indent == Indent::Four { 4 } else { 2 };
    if guard::line_break(text) == "\r\n" {
        options.layout.line_break = LineBreak::Crlf;
    }
    // Trailing spaces in a block scalar are content.
    options.language.trim_trailing_whitespaces = false;
    let formatted = pretty_yaml::format_text(text, &options).map_err(|_| Error::WouldChange)?;
    stop()?;
    // The formatter prefers double quotes; the source's quotes are put back.
    let formatted = quotes::restore(text, formatted);
    stop()?;
    if !events::same_content(text, &formatted) {
        return Err(Error::WouldChange);
    }
    Ok(formatted)
}

/// Whether the text is valid YAML whose document is a mapping or a sequence.
/// Nesting over the limit counts, so that its message is shown. Above the size limit the text
/// is not tried.
pub(crate) fn is_collection(text: &str, cancel: &AtomicBool) -> bool {
    text.len() <= MAX_YAML
        && events::starts_with_collection(text)
        && matches!(validate(text, cancel), Ok(()) | Err(Error::TooDeep(_)))
}

fn validate(text: &str, cancel: &AtomicBool) -> Result<(), Error> {
    // The event parser does not recurse, so it can check the depth for the parsers that do.
    events::check_depth(text, cancel)?;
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
    serde_saphyr::from_multiple_with_options::<IgnoredAny>(text, options)
        .map(drop)
        .map_err(|error| {
            let error = error.without_snippet();
            match error.location() {
                Some(at) => Error::Syntax(SyntaxError {
                    at: Position {
                        line: usize::try_from(at.line()).unwrap_or(1).max(1),
                        column: usize::try_from(at.column()).unwrap_or(1).max(1),
                    },
                    reason: reason(&error.to_string()),
                }),
                None => error_at(text, text.len(), &reason(&error.to_string())),
            }
        })
}

/// The first line of a message, without the position the parser appends.
fn reason(message: &str) -> String {
    let line = message.lines().next().unwrap_or("invalid YAML");
    let line = line.strip_prefix("error: ").unwrap_or(line);
    let end = line.find(" at line ").unwrap_or(line.len());
    line[..end].to_owned()
}
