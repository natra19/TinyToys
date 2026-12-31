//! Putting new content on the clipboard.

use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::time::Duration;

use super::format::{DIB, FILES, UNICODE_TEXT};
use super::formats::register_format;
use super::privacy::Privacy;
use super::publish::{prepare, replace};
use super::{ClipboardError, worker};

/// One thing to place on the clipboard.
pub enum Item {
    Text(String),
    /// A complete `HTML Format` block; build one from a fragment with [`cf_html`].
    Html(Vec<u8>),
    Rtf(Vec<u8>),
    Png(Vec<u8>),
    Dib(Vec<u8>),
    Files(Vec<PathBuf>),
    /// Any other registered or standard global-memory format.
    Raw {
        format: u32,
        data: Vec<u8>,
    },
}

/// Whether a write should stay out of clipboard history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Retention {
    /// A normal entry, as if the user had copied it.
    Normal,
    /// Temporary: excluded from history and sync, marked as TinyToys' own.
    Temporary,
}

/// Builds an `HTML Format` block with correct byte offsets around `fragment`.
pub fn cf_html(fragment: &str) -> Vec<u8> {
    const BEFORE: &str = "<html>\r\n<body>\r\n<!--StartFragment-->";
    const AFTER: &str = "<!--EndFragment-->\r\n</body>\r\n</html>";
    let header = |a: usize, b: usize, c: usize, d: usize| {
        format!(
            "Version:0.9\r\nStartHTML:{a:010}\r\nEndHTML:{b:010}\r\nStartFragment:{c:010}\r\nEndFragment:{d:010}\r\n"
        )
    };
    let start = header(0, 0, 0, 0).len();
    let fragment_start = start + BEFORE.len();
    let fragment_end = fragment_start + fragment.len();
    let end = fragment_end + AFTER.len();
    let mut block = header(start, end, fragment_start, fragment_end);
    block.push_str(BEFORE);
    block.push_str(fragment);
    block.push_str(AFTER);
    block.into_bytes()
}

fn utf16_bytes(units: impl Iterator<Item = u16>) -> Vec<u8> {
    units.flat_map(u16::to_le_bytes).collect()
}

fn drop_files(paths: &[PathBuf]) -> Vec<u8> {
    const HEADER: u32 = 20;
    let mut block = HEADER.to_le_bytes().to_vec();
    block.extend_from_slice(&[0; 12]);
    block.extend_from_slice(&1u32.to_le_bytes()); // fWide
    for path in paths {
        block.extend(utf16_bytes(path.as_os_str().encode_wide().chain([0])));
    }
    block.extend_from_slice(&[0, 0]);
    block
}

fn encode(item: Item) -> (u32, Vec<u8>) {
    match item {
        Item::Text(text) => (UNICODE_TEXT, utf16_bytes(text.encode_utf16().chain([0]))),
        Item::Html(mut data) => {
            data.push(0);
            (register_format("HTML Format"), data)
        }
        Item::Rtf(data) => (register_format("Rich Text Format"), data),
        Item::Png(data) => (register_format("PNG"), data),
        Item::Dib(data) => (DIB, data),
        Item::Files(paths) => (FILES, drop_files(&paths)),
        Item::Raw { format, data } => (format, data),
    }
}

/// Replaces the clipboard with `items` and returns the new sequence number.
///
/// `privacy` is that of the original the content was derived from (default for
/// fresh content); private flags are always carried over. With `only_if`, fails
/// with `Changed` and touches nothing unless the sequence number still equals it.
///
/// `Modified` means the clipboard was emptied and not filled: restore with
/// `Some(sequence)`. After `Timeout` the outcome is unknown.
pub fn write(
    items: Vec<Item>,
    retention: Retention,
    privacy: &Privacy,
    only_if: Option<u32>,
    timeout: Duration,
) -> Result<u32, ClipboardError> {
    let formats: Vec<(u32, Vec<u8>)> = items.into_iter().map(encode).collect();
    let privacy = privacy.clone();
    worker::run(timeout, move |cancel| {
        let prepared = prepare(&privacy, retention == Retention::Temporary, &formats)?;
        let written = replace(prepared, only_if, cancel)?.ok_or(ClipboardError::Changed)?;
        Ok(super::record_write(written))
    })
}

/// Empties the clipboard.
pub fn clear(timeout: Duration) -> Result<u32, ClipboardError> {
    worker::run(timeout, |cancel| {
        let prepared = prepare(&Privacy::default(), false, &[])?;
        let written = replace(prepared, None, cancel)?.ok_or(ClipboardError::Changed)?;
        Ok(super::record_write(written))
    })
}

#[cfg(test)]
mod tests;
