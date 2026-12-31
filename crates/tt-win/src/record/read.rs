//! Reading a recording back: what the trim window shows, and the trimmed copy.
//!
//! [`Preview`] decodes pictures; [`trim`] copies a part without encoding again. Both block and
//! belong on a worker thread of the caller; a [`Preview`] stays on the thread that opened it.
//! The file is only ever opened for reading, and nothing it says is taken on trust: sizes,
//! times and counts are checked. A call into Windows cannot be interrupted; `cancel` is looked
//! at between samples.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::time::Duration;

use tt_core::capture::record::stop::{StopReason, write_failure};

mod pixels;
mod preview;
mod source;
mod trim;

#[cfg(test)]
mod tests;

pub use preview::{Picture, Preview};
pub use trim::{TrimRequest, Trimmed, trim};

/// Longer files are refused.
pub const MAX_LENGTH: Duration = Duration::from_secs(24 * 60 * 60);

/// What a file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Size of the picture as it is shown, after rotation.
    pub width: u32,
    pub height: u32,
    /// From the first picture to the end of the last one.
    pub duration: Duration,
    /// Where a cut can start, from the first picture; in order, the first one zero.
    pub key_frames: Vec<Duration>,
    pub frames: usize,
    pub sound: bool,
    pub bytes: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    #[error("Media Foundation is not installed")]
    NoMediaFoundation,
    #[error("the file cannot be opened or written: {0}")]
    Io(io::Error),
    #[error("this is not an MP4 video")]
    NotAnMp4,
    #[error("the file is damaged")]
    Damaged,
    #[error("the video is too long or too large")]
    TooLarge,
    #[error("the start is not before the end")]
    EmptyRange,
    #[error("the disk is full")]
    DiskFull,
    #[error("the drive does not take a file this large")]
    FileTooLarge,
    #[error("cancelled")]
    Cancelled,
    #[error("the video cannot be read: {0}")]
    Media(windows::core::Error),
}

impl From<windows::core::Error> for ReadError {
    fn from(error: windows::core::Error) -> Self {
        match write_failure(error.code().0) {
            StopReason::DiskFull => Self::DiskFull,
            StopReason::FileTooLarge => Self::FileTooLarge,
            _ => Self::Media(error),
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
        match error.raw_os_error() {
            Some(39 | 112) => Self::DiskFull,
            _ => Self::Io(error),
        }
    }
}

/// A part file in `folder` for a copy to be called `name`, not yet created.
pub fn part_path(folder: &std::path::Path, name: &str) -> io::Result<std::path::PathBuf> {
    crate::record::video::output::part_path(folder, name)
}

fn check(cancel: &AtomicBool) -> Result<(), ReadError> {
    if cancel.load(SeqCst) {
        Err(ReadError::Cancelled)
    } else {
        Ok(())
    }
}
