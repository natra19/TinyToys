//! Recovery copies of text that could not be saved, and what keeps Trash tidy.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tt_core::AppPaths;
use tt_core::convert::LocalTime;
use tt_core::notes::{Document, NoteId};
use tt_win::atomic_file::move_new;

use super::files::{self, ReadError, Stamp};
use super::{IoFailure, Store, StoreError};

const RECOVERY: &str = "notes-recovery";

/// Where recovery copies go: the local folder, which is likely to work when the notes folder
/// does not.
pub fn recovery_folder(paths: &AppPaths) -> PathBuf {
    paths.notes_layout_file().with_file_name(RECOVERY)
}

/// What came of the recovery copies at a start.
#[derive(Default)]
pub struct Imported {
    /// The notes that received text.
    pub received: Vec<NoteId>,
    /// Text the notes folder still refuses, each under an id that no note has. The copies stay.
    pub stuck: Vec<(NoteId, Document)>,
}

/// Keeps a copy of a note that could not be saved, under a name no other copy has: nothing is
/// ever written over. Needs no open [`Store`].
pub fn write_recovery(folder: &Path, id: NoteId, document: &Document) -> Result<(), IoFailure> {
    std::fs::create_dir_all(folder)?;
    let text = document.to_text();
    for name in files::ids_from(id) {
        let path = folder.join(files::note_name(name));
        match files::read(&path) {
            Ok(None) => {
                files::write_atomic(&path, text.as_bytes(), None)?;
                return Ok(());
            }
            // Already kept.
            Ok(Some(found)) if Document::parse(&found.text).body == document.body => return Ok(()),
            Ok(Some(_)) | Err(ReadError::Unreadable) => {}
            Err(ReadError::Io(error)) => return Err(error.into()),
        }
    }
    Err(IoFailure::Other(ErrorKind::AlreadyExists))
}

/// Gives a name of their own to copies whose writing was cut off.
fn adopt_leftovers(folder: &Path) {
    let Ok(leftovers) = files::leftovers(folder) else {
        return;
    };
    for leftover in leftovers {
        let Ok(Some(found)) = files::read(&leftover.path) else {
            continue;
        };
        if found.text.is_empty() {
            files::remove_quietly(&leftover.path);
            continue;
        }
        let free = files::ids_from(leftover.id)
            .map(|id| folder.join(files::note_name(id)))
            .find(|path| !files::exists(path));
        if let Some(path) = free
            && let Err(error) = move_new(&leftover.path, &path)
        {
            tracing::warn!(kind = ?error.kind(), "a recovery copy stays unnamed");
        }
    }
}

impl Store {
    /// Whether anything has the name of this note.
    pub fn exists(&self, id: NoteId) -> bool {
        files::exists(&self.note_path(id))
    }

    /// How many notes there are outside Trash.
    pub fn count(&self) -> usize {
        files::note_ids(&self.notes).map_or(0, |ids| ids.len())
    }

    /// Turns recovery copies into notes. A copy goes only once a note holds its text, byte
    /// for byte.
    pub fn import_recovery(&self, folder: &Path) -> Imported {
        let mut imported = Imported::default();
        adopt_leftovers(folder);
        let Ok(ids) = files::note_ids(folder) else {
            return imported;
        };
        if ids.is_empty() {
            return imported;
        }
        let mut saved: Vec<String> = files::note_ids(&self.notes)
            .into_iter()
            .flatten()
            .filter_map(|id| self.load(id).ok())
            .map(|loaded| loaded.document.body)
            .collect();
        for id in ids {
            let path = folder.join(files::note_name(id));
            let Ok(Some(found)) = files::read(&path) else {
                continue;
            };
            let copy = Document::parse(&found.text);
            if saved.iter().any(|body| body.contains(&copy.body)) {
                files::remove_quietly(&path);
                continue;
            }
            let free = if self.exists(id) {
                self.free_id(id)
            } else {
                Some(id)
            };
            match free.filter(|&free| self.save(free, &copy, None).is_ok()) {
                Some(target) => {
                    files::remove_quietly(&path);
                    saved.push(copy.body);
                    imported.received.push(target);
                }
                None => {
                    let taken = |id| imported.stuck.iter().any(|(other, _)| *other == id);
                    let own = files::ids_from(free.unwrap_or(id)).find(|&id| !taken(id));
                    imported.stuck.push((own.unwrap_or(id), copy));
                }
            }
        }
        imported
    }

    /// Gives a deletion time to the notes in Trash that have none (versions kept after a crash
    /// or a conflict), so that a purge removes them in the end.
    pub fn date_trash(&self, now: LocalTime) -> Result<(), StoreError> {
        let folder = self.trash_dir()?;
        for id in files::note_ids(folder)? {
            let path = folder.join(files::note_name(id));
            let found = match files::read(&path) {
                Ok(Some(found)) => found,
                Ok(None) | Err(ReadError::Unreadable | ReadError::Io(_)) => continue,
            };
            let mut document = Document::parse(&found.text);
            if document.meta.deleted.is_some() {
                continue;
            }
            document.meta.deleted = Some(now);
            let text = document.to_text();
            if let Err(error) = self.write(id, &path, text.as_bytes(), Some(Stamp::of(&found.text)))
            {
                tracing::warn!(%id, kind = ?error.kind(), "could not date a note in the trash");
            }
        }
        Ok(())
    }
}
