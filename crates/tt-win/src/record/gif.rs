//! GIF recording: the pictures go to a compressed temporary file while the screen is recorded,
//! and are encoded after Stop.
//!
//! [`crate::record::video::Recorder::start_gif`] records; [`GifFrames::encode`] makes the file,
//! on a worker thread of the caller. The temporary file is deleted when [`GifFrames`] goes.

use std::io;
use std::path::{Path, PathBuf};

pub(crate) mod encode;
pub(crate) mod sink;
pub(crate) mod store;

#[cfg(test)]
mod tests;

/// The recorded pictures of one GIF. Dropping it deletes them.
#[derive(Debug)]
pub struct GifFrames {
    path: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum GifError {
    #[error("cancelled")]
    Cancelled,
    #[error("there is no picture to encode")]
    Empty,
    #[error("the disk is full")]
    DiskFull,
    #[error("the file cannot be written: {0}")]
    Io(io::Error),
}

impl From<io::Error> for GifError {
    fn from(error: io::Error) -> Self {
        // ERROR_HANDLE_DISK_FULL, ERROR_DISK_FULL
        match error.raw_os_error() {
            Some(39 | 112) => Self::DiskFull,
            _ => Self::Io(error),
        }
    }
}

/// Why [`GifFrames::encode`] made no GIF.
#[derive(Debug)]
pub struct EncodeFailure {
    pub error: GifError,
    /// The recorded pictures, for another try or another folder; `None` after a cancel and
    /// when there was no picture. Dropping them deletes them.
    pub frames: Option<GifFrames>,
}

impl GifFrames {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Writes the GIF to `part`, which must not exist (see [`part_path`]), and moves it to
    /// `name` or the next free name beside it. `progress` gets values from 0 to 1. Blocks;
    /// `cancel` is looked at between pictures. `part` never stays behind. The recorded pictures
    /// are deleted on success and on cancel; after any other failure they are handed back.
    pub fn encode(
        self,
        part: &Path,
        name: &str,
        cancel: &std::sync::atomic::AtomicBool,
        progress: impl FnMut(f32),
    ) -> Result<PathBuf, EncodeFailure> {
        encode::encode(&self.path, part, name, cancel, progress).map_err(|error| {
            let keep = !matches!(error, GifError::Cancelled | GifError::Empty);
            EncodeFailure {
                error,
                frames: keep.then_some(self),
            }
        })
    }
}

impl Drop for GifFrames {
    fn drop(&mut self) {
        if let Err(error) = std::fs::remove_file(&self.path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(kind = ?error.kind(), "couldn't delete the pictures of a GIF");
        }
    }
}

/// A part file in `folder` for a GIF to be called `name`, not yet created. To be noted before
/// [`GifFrames::encode`], so that a crash leaves no half file unknown.
pub fn part_path(folder: &Path, name: &str) -> io::Result<PathBuf> {
    crate::record::video::output::part_path(folder, name)
}
