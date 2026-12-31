//! XML: the source is copied tag by tag; only the whitespace between the children of
//! element-only content changes.

mod scan;
mod validate;

#[cfg(test)]
mod tests;

pub(crate) use scan::{Item, ItemKind, scan};
pub(crate) use validate::parse_document;

use std::sync::atomic::{AtomicBool, Ordering};

use super::Error;
use super::output::Output;

/// Formats `text`; `indent` of `None` minifies. The flag says that a DOCTYPE kept the text
/// from being validated.
pub(crate) fn format(
    text: &str,
    indent: Option<&str>,
    line_break: &str,
    cancel: &AtomicBool,
) -> Result<(String, bool), Error> {
    let scanned = scan(text, cancel)?;
    if !scanned.doctype {
        parse_document(text)?;
    }
    let out = write(text, &scanned.items, indent, line_break, cancel)?;
    Ok((out, scanned.doctype))
}

fn write(
    text: &str,
    items: &[Item],
    indent: Option<&str>,
    line_break: &str,
    cancel: &AtomicBool,
) -> Result<String, Error> {
    let mut out = Output::new();
    let mut depth = 0_usize;
    let mut index = 0;
    while let Some(item) = items.get(index) {
        if index.is_multiple_of(4096) && cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        index += 1;
        if item.kind == ItemKind::Space {
            continue;
        }
        if item.kind == ItemKind::End {
            depth = depth.saturating_sub(1);
        }
        if let Some(indent) = indent
            && !out.is_empty()
        {
            out.line(line_break, indent, depth)?;
        }
        let mut end = item.end;
        if item.kind == ItemKind::Start {
            if item.as_written() {
                // The whole element, up to its end tag.
                end = items.get(item.close).map_or(item.end, |close| close.end);
                index = item.close + 1;
            } else {
                depth += 1;
            }
        }
        out.push(&text[item.start..end])?;
    }
    if indent.is_some() && text.ends_with(['\r', '\n']) && !out.ends_with_break() {
        out.push(line_break)?;
    }
    Ok(out.finish())
}
