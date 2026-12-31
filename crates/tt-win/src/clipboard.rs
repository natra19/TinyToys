//! The clipboard: reading, snapshot and restore, writing.
//!
//! Every call that can block on another program (delayed rendering, a hung owner)
//! runs on its own thread and returns after a timeout; see [`worker`]. Content
//! never appears in `Debug` output or logs.

mod formats;
pub(crate) mod global;
mod open;
mod privacy;
mod publish;
mod read;
mod snapshot;
mod worker;
mod write;

#[cfg(feature = "test-support")]
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use windows::Win32::System::DataExchange::GetClipboardSequenceNumber;

pub use formats::{Unfaithful, format_name, register_format};
pub use privacy::Privacy;
pub use read::{Content, ImageData, read};
pub use snapshot::{Restored, Snapshot, SnapshotFormat, restore, snapshot};
pub use write::{Item, Retention, cf_html, clear, write};

/// Default limit for a call that may wait on another program.
pub const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// Name of the format that marks TinyToys' temporary and restoring writes.
pub const OWN_WRITE: &str = "TinyToys_OwnWrite";

/// Largest amount of data a snapshot or a single read holds.
pub const SIZE_LIMIT: usize = 64 << 20;

/// Standard format ids.
pub mod format {
    pub const TEXT: u32 = 1;
    pub const BITMAP: u32 = 2;
    pub const OEM_TEXT: u32 = 7;
    pub const DIB: u32 = 8;
    pub const UNICODE_TEXT: u32 = 13;
    pub const FILES: u32 = 15;
    pub const DIB_V5: u32 = 17;
}

#[derive(Debug, thiserror::Error)]
pub enum ClipboardError {
    /// Another program holds it, or an earlier read is still stuck in one.
    #[error("the clipboard is busy")]
    Busy,
    /// The program that owns the data did not deliver it in time.
    #[error("the clipboard did not answer in time")]
    Timeout,
    #[error("clipboard call failed: {0}")]
    Os(#[from] windows::core::Error),
    #[error("the clipboard data is too large")]
    TooLarge,
    /// Something else was written since `only_if` was taken; nothing of ours is there.
    #[error("the clipboard changed in the meantime")]
    Changed,
    /// The clipboard was emptied but could not be filled. Restore from a
    /// snapshot with `only_if: Some(sequence)`.
    #[error("the clipboard was emptied by a failed write")]
    Modified { sequence: u32 },
}

/// The open clipboard with a helper window as owner, for delayed rendering.
#[cfg(feature = "test-support")]
pub(crate) fn open_for_helper(
    owner: windows::Win32::Foundation::HWND,
) -> Result<open::OpenedClipboard, ClipboardError> {
    open::OpenedClipboard::open_as(owner)
}

#[cfg(feature = "test-support")]
static LAST_WRITE: AtomicU32 = AtomicU32::new(0);

/// Remembers this process' writes so that tests can tell them from the user's.
fn record_write(sequence: u32) -> u32 {
    #[cfg(feature = "test-support")]
    LAST_WRITE.store(sequence, Ordering::SeqCst);
    sequence
}

#[cfg(feature = "test-support")]
pub(crate) fn last_write() -> u32 {
    LAST_WRITE.load(Ordering::SeqCst)
}

/// Changes whenever anything writes to the clipboard. Never blocks.
pub fn sequence_number() -> u32 {
    // SAFETY: no preconditions.
    unsafe { GetClipboardSequenceNumber() }
}
