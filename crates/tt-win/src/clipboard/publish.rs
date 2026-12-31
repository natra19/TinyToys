//! Replacing the clipboard: everything is allocated first, the privacy and marker
//! formats go in first, and a half-done replacement is emptied and reported.

use super::formats::register_format;
use super::global::Block;
use super::open::OpenedClipboard;
use super::privacy::Privacy;
use super::{ClipboardError, sequence_number};
use crate::lane::Cancel;

/// Formats ready to publish, in publishing order.
pub(super) struct Prepared(Vec<(u32, Block)>);

/// `marked` adds the exclusion format and the own-write marker.
pub(super) fn prepare(
    privacy: &Privacy,
    marked: bool,
    content: &[(u32, Vec<u8>)],
) -> Result<Prepared, ClipboardError> {
    // Content without any format stays truly empty.
    let markers = if content.is_empty() {
        Vec::new()
    } else {
        privacy.formats_to_write(marked)
    };
    let markers = markers
        .iter()
        .map(|(name, data)| (register_format(name), data));
    let content = content.iter().map(|(format, data)| (*format, data));
    let blocks = markers
        .chain(content)
        .map(|(format, data)| Ok((format, Block::new(data)?)))
        .collect::<windows::core::Result<Vec<_>>>()?;
    Ok(Prepared(blocks))
}

/// The new sequence number, or `None` when nothing of ours is on the clipboard
/// because someone else wrote: either before (`only_if`) or right after.
pub(super) fn replace(
    prepared: Prepared,
    only_if: Option<u32>,
    cancel: &Cancel,
) -> Result<Option<u32>, ClipboardError> {
    let clipboard = OpenedClipboard::open()?;
    if cancel.is_cancelled() {
        return Err(ClipboardError::Timeout);
    }
    if only_if.is_some_and(|expected| expected != sequence_number()) {
        return Ok(None);
    }
    clipboard.empty()?;
    for (format, block) in prepared.0 {
        if let Err(error) = clipboard.set_block(format, block) {
            tracing::error!(format, error = %error, "clipboard left empty after a failed write");
            // Never leave a partial clipboard behind.
            let _ = clipboard.empty();
            let sequence = clipboard.close().unwrap_or_else(sequence_number);
            return Err(ClipboardError::Modified { sequence });
        }
    }
    Ok(clipboard.close())
}
