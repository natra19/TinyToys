//! Note files on disk. Every change is made so that a crash, a full disk or another program
//! leaves a whole old or a whole new note. Meant to be used from one thread; it blocks on IO.
//!
//! Errors and logs never carry note text, titles or paths.

mod error;
mod files;
mod layout;
mod recover;
mod safety;
mod trash;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tt_core::AppPaths;
use tt_core::notes::{Document, Meta, NoteId, Summary, summary};

pub use error::{IoFailure, SaveError, StoreError};
pub use files::Stamp;
pub use layout::{Layout, NoteState};
pub use safety::{Imported, recovery_folder, write_recovery};

use files::{Found, ReadError};

pub(crate) use files::ids_from;

/// A note as listed.
#[derive(Clone)]
pub struct Entry {
    pub id: NoteId,
    pub state: EntryState,
    /// The last edit, when the file system tells.
    pub modified: Option<SystemTime>,
}

#[derive(Clone)]
pub enum EntryState {
    Readable {
        meta: Meta,
        summary: Summary,
        body: String,
    },
    /// Not UTF-8, locked, too large, a folder or a link. It is left as it is.
    Unreadable,
}

/// A note and the state of its file when it was read.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub document: Document,
    pub stamp: Stamp,
}

/// The file of a note compared with a stamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disk {
    Same,
    Changed,
    Missing,
    /// It cannot be read now.
    Unreadable,
}

#[derive(Debug)]
pub struct Store {
    notes: PathBuf,
    trash: PathBuf,
    layout: PathBuf,
}

impl Store {
    /// Creates the folders and finishes what an interrupted run left behind. Purges nothing.
    pub fn open(paths: &AppPaths) -> Result<Store, StoreError> {
        let store = Store {
            notes: paths.notes_dir(),
            trash: paths.notes_trash_dir(),
            layout: paths.notes_layout_file(),
        };
        std::fs::create_dir_all(&store.notes)?;
        // A link or a file in place of `trash` leaves the notes usable; trash calls fail.
        if let Err(error) = std::fs::create_dir_all(&store.trash) {
            tracing::warn!(kind = ?error.kind(), "trash folder unavailable");
        }
        store.recover();
        Ok(store)
    }

    /// The notes that are not in Trash, the last edited first.
    pub fn list(&self) -> Result<Vec<Entry>, StoreError> {
        entries(&self.notes)
    }

    /// The notes in Trash, the last edited first.
    pub fn trash(&self) -> Result<Vec<Entry>, StoreError> {
        entries(self.trash_dir()?)
    }

    pub fn load(&self, id: NoteId) -> Result<Loaded, StoreError> {
        match files::read(&self.note_path(id)) {
            Ok(Some(found)) => Ok(Loaded {
                stamp: Stamp::of(&found.text),
                document: Document::parse(&found.text),
            }),
            Ok(None) => Err(StoreError::NotFound),
            Err(ReadError::Unreadable) => Err(StoreError::Unreadable),
            Err(ReadError::Io(error)) => Err(error.into()),
        }
    }

    /// Writes a note. `expected` is the stamp of the file this text is based on, or `None` for a
    /// note that has no file. Anything else found on disk is left alone and reported.
    pub fn save(
        &self,
        id: NoteId,
        document: &Document,
        expected: Option<Stamp>,
    ) -> Result<Stamp, SaveError> {
        let path = self.note_path(id);
        let text = document.to_text();
        let base = match (files::read(&path), expected) {
            (Ok(None), None) => None,
            (Ok(None), Some(_)) => return Err(SaveError::Missing),
            (Ok(Some(found)), Some(stamp)) if Stamp::of(&found.text) == stamp => {
                if found.text == text {
                    return Ok(stamp);
                }
                Some(stamp)
            }
            (Ok(Some(_)) | Err(ReadError::Unreadable), _) => return Err(SaveError::Conflict),
            (Err(ReadError::Io(error)), _) => return Err(SaveError::Io(error.into())),
        };
        std::fs::create_dir_all(&self.notes)?;
        self.write(id, &path, text.as_bytes(), base)?;
        Ok(Stamp::of(&text))
    }

    pub fn check(&self, id: NoteId, stamp: &Stamp) -> Disk {
        match files::read(&self.note_path(id)) {
            Ok(Some(found)) if Stamp::of(&found.text) == *stamp => Disk::Same,
            Ok(Some(_)) => Disk::Changed,
            Ok(None) => Disk::Missing,
            Err(_) => Disk::Unreadable,
        }
    }

    /// Writes over the content `base`. The replaced version is removed, unless another program
    /// changed it just before the swap: then it is kept in Trash.
    fn write(
        &self,
        id: NoteId,
        path: &Path,
        bytes: &[u8],
        base: Option<Stamp>,
    ) -> std::io::Result<()> {
        let Some(backup) = files::write_atomic(path, bytes, base)? else {
            return Ok(());
        };
        match files::read(&backup) {
            Ok(Some(found)) if Some(Stamp::of(&found.text)) == base => {
                files::remove_quietly(&backup);
            }
            Ok(Some(_)) | Err(ReadError::Unreadable) => {
                if !self.keep_in_trash(id, &backup) {
                    files::keep_backup(&backup);
                }
            }
            // A leftover is dealt with at the next start.
            Ok(None) | Err(ReadError::Io(_)) => {}
        }
        Ok(())
    }

    fn note_path(&self, id: NoteId) -> PathBuf {
        self.notes.join(files::note_name(id))
    }

    /// The trash folder, unless it has become a link that leads elsewhere.
    fn trash_dir(&self) -> Result<&Path, StoreError> {
        match std::fs::symlink_metadata(&self.trash) {
            Ok(meta) if !meta.is_dir() => Err(StoreError::Unreadable),
            _ => Ok(&self.trash),
        }
    }
}

fn entry(id: NoteId, path: &Path) -> Option<Entry> {
    let (state, modified) = match files::read(path) {
        Ok(Some(Found { text, modified })) => {
            let document = Document::parse(&text);
            let state = EntryState::Readable {
                summary: summary(&document.body),
                meta: document.meta,
                body: document.body,
            };
            (state, modified)
        }
        Ok(None) => return None,
        Err(_) => {
            let modified = std::fs::symlink_metadata(path).and_then(|m| m.modified());
            (EntryState::Unreadable, modified.ok())
        }
    };
    Some(Entry {
        id,
        state,
        modified,
    })
}

fn entries(folder: &Path) -> Result<Vec<Entry>, StoreError> {
    let mut entries: Vec<Entry> = files::note_ids(folder)?
        .into_iter()
        .filter_map(|id| entry(id, &folder.join(files::note_name(id))))
        .collect();
    entries.sort_by_key(|e| std::cmp::Reverse((e.modified, e.id)));
    Ok(entries)
}

#[cfg(test)]
mod tests;
