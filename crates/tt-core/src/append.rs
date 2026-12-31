//! The append-copy collection: it lasts while the clipboard still holds it, which is checked on
//! demand against the clipboard sequence number.

use std::fmt;

use thiserror::Error;

use crate::convert::MAX_TEXT_BYTES;

#[cfg(test)]
mod tests;

/// Why a selection could not be appended. The collection is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum CollectionError {
    #[error("text is too large")]
    TooLarge,
}

/// A collection that is ready to be written to the clipboard. Pass it to [`Collection::commit`]
/// once the write succeeded.
pub struct Appended {
    text: String,
    count: usize,
}

impl Appended {
    /// The joined text to put on the clipboard.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Number of items in it.
    pub fn count(&self) -> usize {
        self.count
    }
}

impl fmt::Debug for Appended {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Appended")
            .field("bytes", &self.text.len())
            .field("count", &self.count)
            .finish()
    }
}

struct Live {
    items: Appended,
    sequence: u32,
}

/// The collected text, held in memory only.
///
/// `sequence` arguments are clipboard sequence numbers. "Before" means read before the app
/// sent Ctrl+C, because the copy itself changes the number.
#[derive(Default)]
pub struct Collection {
    live: Option<Live>,
}

impl Collection {
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of items while the clipboard still holds the collection, else 0.
    pub fn count(&self, sequence: u32) -> usize {
        self.current(sequence).map_or(0, |live| live.items.count)
    }

    /// Joins `selection` to the live collection, or starts a new one with the selection only.
    /// Nothing changes until [`Collection::commit`].
    pub fn prepare(
        &self,
        sequence_before: u32,
        selection: &str,
        separator: &str,
    ) -> Result<Appended, CollectionError> {
        let previous = self.current(sequence_before).map(|live| &live.items);
        let length = previous.map_or(0, |p| p.text.len() + separator.len()) + selection.len();
        if length > MAX_TEXT_BYTES {
            return Err(CollectionError::TooLarge);
        }
        let mut text = String::with_capacity(length);
        if let Some(previous) = previous {
            text.push_str(&previous.text);
            text.push_str(separator);
        }
        text.push_str(selection);
        Ok(Appended {
            text,
            count: previous.map_or(0, |p| p.count) + 1,
        })
    }

    /// Records a written collection with the sequence number the write produced.
    pub fn commit(&mut self, items: Appended, sequence_after_write: u32) {
        self.live = Some(Live {
            items,
            sequence: sequence_after_write,
        });
    }

    /// Call after the app put the previous clipboard back (a paste with restore, a refused or
    /// oversized append). A collection that was live before stays live.
    pub fn restored(&mut self, sequence_before: u32, sequence_after_restore: u32) {
        if let Some(live) = self.live.as_mut()
            && live.sequence == sequence_before
        {
            live.sequence = sequence_after_restore;
        }
    }

    /// Forgets the collection. The clipboard is not touched.
    pub fn clear(&mut self) {
        self.live = None;
    }

    fn current(&self, sequence: u32) -> Option<&Live> {
        self.live.as_ref().filter(|live| live.sequence == sequence)
    }
}

impl fmt::Debug for Collection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Collection")
            .field("items", &self.live.as_ref().map(|live| &live.items))
            .field("sequence", &self.live.as_ref().map(|live| live.sequence))
            .finish()
    }
}
