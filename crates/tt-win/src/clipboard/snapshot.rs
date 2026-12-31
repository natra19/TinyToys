//! Keeping the clipboard and putting it back.

use std::fmt;
use std::time::Duration;

use super::formats::{Treatment, Unfaithful, format_name, treatment};
use super::open::OpenedClipboard;
use super::privacy::Privacy;
use super::publish::{prepare, replace};
use super::{ClipboardError, SIZE_LIMIT, sequence_number, worker};

#[derive(Clone)]
pub struct SnapshotFormat {
    pub id: u32,
    pub data: Vec<u8>,
}

impl fmt::Debug for SnapshotFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "format {} ({} bytes)", self.id, self.data.len())
    }
}

/// An in-memory copy of the clipboard. Never written to disk.
#[derive(Debug, Clone)]
pub struct Snapshot {
    /// In clipboard order, without the privacy formats and synthesized ones.
    pub formats: Vec<SnapshotFormat>,
    pub privacy: Privacy,
    /// Sequence number when it was taken.
    pub sequence: u32,
    /// Empty when the snapshot is faithful.
    pub problems: Vec<Unfaithful>,
}

impl Snapshot {
    pub fn is_faithful(&self) -> bool {
        self.problems.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Restored {
    /// Carries the sequence number after the restore.
    Done(u32),
    /// Someone else wrote since; nothing was touched.
    Changed,
}

fn take(clipboard: &OpenedClipboard) -> Snapshot {
    let all = clipboard.formats();
    let privacy = Privacy::read(clipboard, &all);
    let handled = Privacy::format_ids();
    let mut formats = Vec::new();
    let mut problems = Vec::new();
    let mut total = 0;
    for (index, &id) in all.iter().enumerate() {
        if handled.contains(&id) {
            continue;
        }
        match treatment(&all, index, &format_name(id)) {
            Treatment::Skip => {}
            Treatment::Refuse(problem) => problems.push(problem),
            // The size is asked first so that nothing over the limit is copied.
            Treatment::Copy if total + clipboard.size(id) > SIZE_LIMIT => {
                problems.push(Unfaithful::TooLarge);
            }
            Treatment::Copy => match clipboard.bytes(id) {
                Some(data) => {
                    total += data.len();
                    formats.push(SnapshotFormat { id, data });
                }
                None => problems.push(Unfaithful::Unreadable(id)),
            },
        }
    }
    Snapshot {
        formats,
        privacy,
        sequence: sequence_number(),
        problems,
    }
}

/// Copies the clipboard. A `Timeout` or `Busy` error means no faithful copy exists.
pub fn snapshot(timeout: Duration) -> Result<Snapshot, ClipboardError> {
    worker::run(timeout, |_| Ok(take(&OpenedClipboard::open()?)))
}

/// Writes the snapshot back with the exclusion and own-write markers.
///
/// `Modified` means the clipboard was emptied and not filled: call again with
/// `Some(sequence)`. With `only_if`, does nothing unless the sequence number still equals it; the
/// check happens while the clipboard is held, so nothing can slip in between.
pub fn restore(
    snapshot: &Snapshot,
    only_if: Option<u32>,
    timeout: Duration,
) -> Result<Restored, ClipboardError> {
    let privacy = snapshot.privacy.clone();
    let formats: Vec<(u32, Vec<u8>)> = snapshot
        .formats
        .iter()
        .map(|f| (f.id, f.data.clone()))
        .collect();
    worker::run(timeout, move |cancel| {
        // An empty snapshot is restored as an empty clipboard.
        let prepared = prepare(&privacy, true, &formats)?;
        Ok(match replace(prepared, only_if, cancel)? {
            Some(sequence) => Restored::Done(super::record_write(sequence)),
            None => Restored::Changed,
        })
    })
}
