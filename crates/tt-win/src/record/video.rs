//! Screen recording to a fragmented MP4: frames from [`crate::grab`], cropped, scaled and turned
//! into NV12 on the graphics card, encoded by Media Foundation.
//!
//! [`Recorder`] runs a capture thread and a writer thread. The file is written as
//! `<name>.part` and moved into place when it is finished; [`recover`] saves one that was left
//! behind. Nothing of the picture or of file names is logged.

use std::path::PathBuf;
use std::time::Duration;

use tt_core::capture::Rect;
use tt_core::capture::record::stop::{Limits, StopReason};

use crate::grab::GrabError;

pub(crate) mod convert;
mod feed;
pub(crate) mod mf;
mod mouse;
pub(crate) mod muxer;
pub(crate) mod output;
mod producer;
mod recorder;
mod seekable;
#[cfg(test)]
pub(crate) mod tests;
pub(crate) mod writer;

pub use mf::{available, clock};
pub use output::{Recovery, recover};
pub use recorder::{Controller, GifOutcome, Recorder, SoundInput, Status};

/// Sound is 48 kHz, 16-bit, two interleaved channels.
pub const SOUND_RATE: u32 = 48_000;
pub const SOUND_CHANNELS: u32 = 2;

/// One recording.
#[derive(Debug, Clone)]
pub struct Settings {
    /// Must exist.
    pub folder: PathBuf,
    /// The wanted file name with `.mp4`; ` (2)` and so on is added when it is taken.
    pub name: String,
    /// Ceiling of frames per second: 30 or 60.
    pub frame_rate: u32,
    /// Physical pixels of the virtual desktop, inside one monitor.
    pub region: Rect,
    /// Show the mouse pointer.
    pub cursor: bool,
    /// Draw a ring at each mouse button press; raw input is listened to only while recording.
    pub clicks: bool,
    /// The file gets a sound track, fed through [`Recorder::sound`].
    pub sound: bool,
    pub limits: Limits,
}

/// What is left of a recording.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kept {
    Saved {
        path: PathBuf,
        bytes: u64,
    },
    /// It could not be moved into place; [`recover`] can try again.
    Part(PathBuf),
    /// Discarded, or nothing playable was written.
    Nothing,
}

/// How a recording ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub reason: StopReason,
    pub kept: Kept,
    /// Length of the video that was handed to the file.
    pub duration: Duration,
    /// Pictures left out because the encoder or the disk was too slow.
    pub dropped: u64,
}

/// Why a recording did not start.
#[derive(Debug, thiserror::Error)]
pub enum RecordError {
    #[error("Media Foundation is not installed")]
    NoMediaFoundation,
    #[error("the area is smaller than 64 by 64 pixels")]
    TooSmall,
    #[error("the area is not inside one monitor")]
    OneScreen,
    #[error("not enough disk space")]
    NotEnoughSpace,
    #[error("the folder cannot be written: {0}")]
    Folder(#[from] std::io::Error),
    #[error("the screen cannot be captured: {0}")]
    Capture(#[from] GrabError),
    #[error("the video cannot be encoded: {0}")]
    Encoder(#[from] windows::core::Error),
    #[error("a recording thread ended unexpectedly")]
    Thread,
}
