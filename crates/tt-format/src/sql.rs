//! SQL: not validated. Formatted with `sqlformat`, then the layout is compared.
//!
//! Literals, block comments and a few constructs `sqlformat` would take apart are replaced by
//! placeholders first, so it never sees them and they come back byte for byte.

mod cost;
mod layout;
mod mask;
mod tokens;

#[cfg(test)]
mod tests;

use std::sync::atomic::{AtomicBool, Ordering};

use sqlformat::{FormatOptions, QueryParams};

use super::{Error, Indent, guard};

pub(crate) fn format(text: &str, indent: Indent, cancel: &AtomicBool) -> Result<String, Error> {
    let stop = || {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        Ok(())
    };
    let (source, escapes) = tokens::read(text).ok_or(Error::WouldChange)?;
    stop()?;
    // The data rows of `COPY ... FROM stdin` are not SQL.
    if layout::copies_from_stdin(text, &source) {
        return Err(Error::WouldChange);
    }
    let masked = mask::mask(text, &source);
    cost::check(&masked.text, indent.unit().len())?;
    stop()?;
    let options = FormatOptions {
        indent: match indent {
            Indent::Two => sqlformat::Indent::Spaces(2),
            Indent::Four => sqlformat::Indent::Spaces(4),
            Indent::Tab => sqlformat::Indent::Tabs,
        },
        // Keeps `[quoted names]` whole; the generic dialect spaces their insides.
        dialect: sqlformat::Dialect::SQLServer,
        ..FormatOptions::default()
    };
    let formatted = sqlformat::format(&masked.text, &QueryParams::None, &options);
    stop()?;
    let formatted = masked.restore(&formatted).ok_or(Error::WouldChange)?;
    let result = tokens::tokenize(&formatted, escapes).tokens;
    stop()?;
    if !layout::same(text, &source, &formatted, &result) {
        return Err(Error::WouldChange);
    }
    let line_break = guard::line_break(text);
    let mut out = tokens::with_line_break(&formatted, &result, line_break);
    if text.ends_with('\n') {
        out.push_str(line_break);
    }
    Ok(out)
}
