//! The copy of the kept part, behind a trait, and the real one.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use tt_core::capture::names::with_note;
use tt_win::record::read::{self, ReadError, TrimRequest, Trimmed};

use crate::record::ledger::Ledger;

/// What to copy. The original is only read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Job {
    pub source: PathBuf,
    pub start: Duration,
    pub end: Duration,
}

impl Job {
    /// `<name> (trimmed).mp4`, beside the original.
    pub(crate) fn target(&self) -> Option<(&Path, String)> {
        let name = self.source.file_name()?.to_str()?;
        Some((self.source.parent()?, with_note(name, "trimmed")))
    }
}

/// Makes the copy. Blocks.
pub(crate) trait Cutter: Send + Sync {
    fn cut(
        &self,
        job: &Job,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<Trimmed, ReadError>;
}

pub(crate) struct LiveCutter {
    /// Notes the part file, so that a crash leaves no half copy unknown.
    pub scraps: Ledger,
}

impl Cutter for LiveCutter {
    fn cut(
        &self,
        job: &Job,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<Trimmed, ReadError> {
        let (folder, name) = job
            .target()
            .ok_or_else(|| ReadError::from(io::Error::from(io::ErrorKind::InvalidInput)))?;
        let part = read::part_path(folder, &name)?;
        self.scraps.add(&part);
        let request = TrimRequest {
            source: &job.source,
            part: &part,
            name: &name,
            start: job.start,
            end: job.end,
        };
        let done = read::trim(&request, cancel, progress);
        // renamed or removed by now
        self.scraps.forget_scrap(&part);
        done
    }
}
