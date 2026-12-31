//! `quick-access-recent.toml`: the app id and time of the starts from Quick Access, beside
//! the layout. Everything here blocks: call it on a worker. Nothing of it is logged.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use tt_core::quick_access::{RecentLaunch, parse_recent, to_toml_recent};
use tt_win::atomic_file::{self, Existing};

const FILE: &str = "quick-access-recent.toml";

#[derive(Default)]
pub(crate) struct History {
    /// One read or write at a time.
    file: Mutex<()>,
    /// Raised by Clear and Turn off: a start recorded before it is not written after it.
    generation: AtomicU64,
}

impl History {
    pub(crate) fn read(&self, folder: &Path) -> Vec<RecentLaunch> {
        let _held = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        read(folder)
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    pub(crate) fn forget_pending(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    /// Changes the file, unless it was cleared since `generation`.
    pub(crate) fn update(
        &self,
        folder: &Path,
        generation: u64,
        change: impl FnOnce(&mut Vec<RecentLaunch>),
    ) -> io::Result<()> {
        let _held = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        if generation != self.generation() {
            return Ok(());
        }
        let mut launches = read(folder);
        change(&mut launches);
        write(folder, &launches)
    }

    /// Writes `launches`; with none, the file is deleted.
    pub(crate) fn replace(&self, folder: &Path, launches: &[RecentLaunch]) -> io::Result<()> {
        let _held = self.file.lock().unwrap_or_else(PoisonError::into_inner);
        write(folder, launches)
    }
}

fn read(folder: &Path) -> Vec<RecentLaunch> {
    fs::read(folder.join(FILE)).map_or_else(|_| Vec::new(), |bytes| parse_recent(&bytes))
}

fn write(folder: &Path, launches: &[RecentLaunch]) -> io::Result<()> {
    let path = folder.join(FILE);
    if launches.is_empty() {
        return match fs::remove_file(path) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let text = to_toml_recent(launches).map_err(|_| io::Error::from(ErrorKind::InvalidData))?;
    fs::create_dir_all(folder)?;
    atomic_file::write(&path, text.as_bytes(), Existing::Replace).map_err(io::Error::other)
}
