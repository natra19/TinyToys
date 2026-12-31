//! `quick-access.toml` on disk. Everything here blocks: call it on a worker.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use tt_core::quick_access::{Board, FileAction, FileState, Loaded, ReadOnly, load, to_toml};
use tt_win::atomic_file::{self, Existing};

#[cfg(test)]
mod tests;

const FILE: &str = "quick-access.toml";

#[derive(Debug, thiserror::Error)]
pub(crate) enum SaveError {
    #[error("the layout is read-only")]
    ReadOnly,
    #[error("writing the layout: {0}")]
    Io(#[from] io::Error),
    #[error("the layout could not be written as TOML")]
    Format,
    /// Restored to the default, or deleted, since it was read.
    #[error("the layout file is gone")]
    Removed,
}

/// The file during one popup session.
pub(crate) struct Store {
    path: PathBuf,
    read_only: bool,
    /// Something in the file was rejected; it is copied before the first write.
    copy_to_bad: bool,
    backed_up: bool,
    /// The file was there when it was read or last written.
    existed: bool,
}

impl Store {
    /// Reads the layout. An invalid file is renamed at once; when that fails the layout is
    /// read-only, so that the file is never overwritten.
    pub(crate) fn open(folder: &Path) -> (Self, Loaded) {
        let path = folder.join(FILE);
        let bytes = fs::read(&path);
        let mut loaded = load(match &bytes {
            Ok(bytes) => FileState::Content(bytes),
            Err(error) if error.kind() == ErrorKind::NotFound => FileState::Missing,
            Err(error) => {
                tracing::warn!(code = error.raw_os_error(), "the layout could not be read");
                FileState::Unreadable
            }
        });
        if loaded.action == FileAction::RenameToBad
            && let Err(error) = fs::rename(&path, beside(&path, "bad"))
        {
            tracing::warn!(code = error.raw_os_error(), "the invalid layout stays");
            loaded.read_only = Some(ReadOnly::Unreadable);
            loaded.notice = None;
        }
        let store = Self {
            existed: path.exists(),
            path,
            read_only: loaded.read_only.is_some(),
            copy_to_bad: loaded.action == FileAction::CopyToBad,
            backed_up: false,
        };
        (store, loaded)
    }

    /// Writes the board atomically, after the copies the file still owes.
    pub(crate) fn save(&mut self, board: &Board) -> Result<(), SaveError> {
        if self.read_only {
            return Err(SaveError::ReadOnly);
        }
        let text = to_toml(board).map_err(|_| SaveError::Format)?;
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)?;
        }
        let exists = self.path.try_exists()?;
        // writing it again would undo "Restore default layout"
        if self.existed && !exists {
            return Err(SaveError::Removed);
        }
        if exists {
            if self.copy_to_bad {
                fs::copy(&self.path, beside(&self.path, "bad"))?;
                self.copy_to_bad = false;
            }
            if !self.backed_up {
                let mut backup = self.path.clone().into_os_string();
                backup.push(".bak");
                fs::copy(&self.path, backup)?;
            }
        }
        atomic_file::write(&self.path, text.as_bytes(), Existing::Replace)?;
        self.backed_up = true;
        self.existed = true;
        Ok(())
    }
}

/// `<file>.<kind>-<seconds>`, with the first number from now on that is free.
fn beside(path: &Path, kind: &str) -> PathBuf {
    let mut seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    loop {
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".{kind}-{seconds}"));
        let candidate = PathBuf::from(name);
        if !candidate.exists() {
            return candidate;
        }
        seconds += 1;
    }
}
