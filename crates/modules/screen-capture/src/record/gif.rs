//! The pictures of a recorded GIF, behind a trait, and where they wait to be encoded.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tt_core::capture::record::stop::StopReason;
use tt_win::record::gif::{GifError, GifFrames};
use tt_win::record::video::GifOutcome;

/// Why no GIF was made, and the pictures for another try when they are still there.
pub(crate) struct Failed {
    pub error: GifError,
    pub pictures: Option<Box<dyn Pictures>>,
}

/// Recorded pictures. Dropping them deletes them.
pub(crate) trait Pictures: Send {
    /// As `GifFrames::encode`: blocks, writes `part` and publishes it under `name`.
    fn encode(
        self: Box<Self>,
        part: &Path,
        name: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PathBuf, Failed>;
}

impl Pictures for GifFrames {
    fn encode(
        self: Box<Self>,
        part: &Path,
        name: &str,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<PathBuf, Failed> {
        GifFrames::encode(*self, part, name, cancel, progress).map_err(|failure| Failed {
            error: failure.error,
            pictures: failure.frames.map(|f| Box::new(f) as Box<dyn Pictures>),
        })
    }
}

/// Filled by the recorder when it ends, emptied by whoever encodes. The message and the
/// thread that finishes the recording both know it, so that the pictures are not lost when
/// the message never arrives.
#[derive(Clone, Default)]
pub(crate) struct Slot(Arc<Mutex<Option<Box<dyn Pictures>>>>);

impl Slot {
    fn lock(&self) -> MutexGuard<'_, Option<Box<dyn Pictures>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn put(&self, pictures: Box<dyn Pictures>) {
        *self.lock() = Some(pictures);
    }

    pub(crate) fn take(&self) -> Option<Box<dyn Pictures>> {
        self.lock().take()
    }

    pub(crate) fn full(&self) -> bool {
        self.lock().is_some()
    }
}

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Slot({})", self.full())
    }
}

/// A GIF recording that ended.
#[derive(Debug)]
pub(crate) struct Gif {
    pub reason: StopReason,
    pub duration: Duration,
    pub dropped: u64,
    /// For its card.
    pub warnings: Vec<&'static str>,
    pub pictures: Slot,
}

impl Gif {
    pub(crate) fn new(outcome: GifOutcome, slot: &Slot) -> Self {
        if let Some(frames) = outcome.frames {
            slot.put(Box::new(frames));
        }
        Self {
            reason: outcome.reason,
            duration: outcome.duration,
            dropped: outcome.dropped,
            warnings: Vec::new(),
            pictures: slot.clone(),
        }
    }
}
