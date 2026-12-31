//! TOML: validated with `toml_edit`, formatted with `taplo`, and the two documents compared.

mod check;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};

use taplo::formatter::Options;
use toml_edit::DocumentMut;

use super::json::error_at;
use super::{Error, Indent, MAX_TOML, guard};

pub(crate) fn format(text: &str, indent: Indent, cancel: &AtomicBool) -> Result<String, Error> {
    let stop = || {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        Ok(())
    };
    if text.len() > MAX_TOML {
        return Err(Error::TomlTooLarge);
    }
    check::depth(text, indent.unit().len(), cancel)?;
    let source = parse(text)?;
    stop()?;
    let options = Options {
        indent_string: indent.unit().to_owned(),
        crlf: guard::line_break(text) == "\r\n",
        trailing_newline: text.ends_with('\n'),
        // Aligning comments takes quadratic time in `taplo`.
        align_comments: false,
        align_single_comments: false,
        ..Options::default()
    };
    let formatted = taplo::formatter::format(text, options);
    stop()?;
    let unchanged = parse(&formatted).is_ok_and(|result| {
        check::data(&source) == check::data(&result)
            && check::comments(text) == check::comments(&formatted)
    });
    if !unchanged {
        return Err(Error::WouldChange);
    }
    Ok(formatted)
}

/// Whether the text is valid TOML, for detection. Above the size limit it is not tried.
pub(crate) fn parses(text: &str, cancel: &AtomicBool) -> bool {
    text.len() <= MAX_TOML && check::depth(text, 1, cancel).is_ok() && parse(text).is_ok()
}

fn parse(text: &str) -> Result<DocumentMut, Error> {
    text.parse::<DocumentMut>().map_err(|error| {
        let at = error.span().map_or(text.len(), |span| span.start);
        let reason = error.message().lines().next().unwrap_or("invalid TOML");
        error_at(text, at, reason)
    })
}
