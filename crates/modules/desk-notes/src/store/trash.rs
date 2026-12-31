//! Deleting and restoring. A note's text is rewritten where it is and then moved, so there is
//! never a second copy to get out of step.

use std::path::Path;

use tt_core::convert::LocalTime;
use tt_core::notes::{Document, NoteId};
use tt_win::atomic_file::move_new;

use super::files::{self, ReadError, Stamp};
use super::{Store, StoreError};

const SECONDS_PER_DAY: i64 = 86_400;

/// Seconds since a fixed day, for differences between local times.
fn seconds(time: LocalTime) -> i64 {
    // Days from the civil date, with the year starting in March.
    let month = i64::from(time.month);
    let year = i64::from(time.year) - i64::from(month <= 2);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(time.day) - 1;
    let days = year * 365 + year / 4 - year / 100 + year / 400 + day_of_year;
    days * SECONDS_PER_DAY
        + i64::from(time.hour) * 3600
        + i64::from(time.minute) * 60
        + i64::from(time.second)
}

impl Store {
    /// Sets or clears the deletion time in the file. A file that cannot be read as text is left
    /// as it is. Returns the earlier content if it was rewritten.
    fn mark(
        &self,
        id: NoteId,
        path: &Path,
        deleted: Option<LocalTime>,
    ) -> Result<Option<String>, StoreError> {
        let found = match files::read(path) {
            Ok(Some(found)) => found,
            Ok(None) => return Err(StoreError::NotFound),
            Err(ReadError::Unreadable) => return Ok(None),
            Err(ReadError::Io(error)) => return Err(error.into()),
        };
        let mut document = Document::parse(&found.text);
        document.meta.deleted = deleted;
        let text = document.to_text();
        if text == found.text {
            return Ok(None);
        }
        self.write(id, path, text.as_bytes(), Some(Stamp::of(&found.text)))?;
        Ok(Some(found.text))
    }

    /// Puts the earlier content back after a move that failed.
    fn unmark(&self, id: NoteId, path: &Path, earlier: Option<String>) {
        let Some(earlier) = earlier else {
            return;
        };
        if let Ok(Some(found)) = files::read(path) {
            let base = Some(Stamp::of(&found.text));
            if let Err(error) = self.write(id, path, earlier.as_bytes(), base) {
                tracing::warn!(%id, kind = ?error.kind(), "could not undo the deletion mark");
            }
        }
    }

    /// Moves a note to Trash. Returns its id there, which differs only if that was taken.
    pub fn move_to_trash(&self, id: NoteId, now: LocalTime) -> Result<NoteId, StoreError> {
        self.trash_dir()?;
        self.settle(&self.notes, id);
        let path = self.note_path(id);
        let earlier = self.mark(id, &path, Some(now))?;
        self.move_file_to_trash(id)
            .inspect_err(|_| self.unmark(id, &path, earlier))
    }

    pub(super) fn move_file_to_trash(&self, id: NoteId) -> Result<NoteId, StoreError> {
        let trash = self.trash_dir()?;
        std::fs::create_dir_all(trash)?;
        let taken = files::exists(&trash.join(files::note_name(id)));
        let there = if taken {
            self.free_id(id).ok_or(StoreError::Unreadable)?
        } else {
            id
        };
        move_new(&self.note_path(id), &trash.join(files::note_name(there)))?;
        Ok(there)
    }

    /// Brings a note back. Returns its id, which differs only if a note already has the old one.
    pub fn restore(&self, id: NoteId) -> Result<NoteId, StoreError> {
        let folder = self.trash_dir()?;
        self.settle(folder, id);
        let source = folder.join(files::note_name(id));
        if !files::exists(&source) {
            return Err(StoreError::NotFound);
        }
        let there = if files::exists(&self.note_path(id)) {
            self.free_id(id).ok_or(StoreError::Unreadable)?
        } else {
            id
        };
        let path = self.note_path(there);
        // Moved first: a crash before the mark is removed sends it back to Trash.
        move_new(&source, &path)?;
        if let Err(error) = self.mark(there, &path, None) {
            let _ = move_new(&path, &source).inspect_err(|e| {
                tracing::warn!(%id, kind = ?e.kind(), "restore left half done");
            });
            return Err(error);
        }
        Ok(there)
    }

    /// Removes a note in Trash for good.
    pub fn delete_forever(&self, id: NoteId) -> Result<(), StoreError> {
        let folder = self.trash_dir()?;
        self.settle(folder, id);
        let path = folder.join(files::note_name(id));
        if !files::exists(&path) {
            return Err(StoreError::NotFound);
        }
        std::fs::remove_file(path)?;
        Ok(())
    }

    /// Deletes what was moved to Trash more than `days` days before `now`. A note without a
    /// deletion time, or with one later than `now`, stays. Returns how many went.
    pub fn purge(&self, days: u32, now: LocalTime) -> Result<usize, StoreError> {
        let limit = i64::from(days) * SECONDS_PER_DAY;
        let mut purged = 0;
        for id in files::note_ids(self.trash_dir()?)? {
            let path = self.trash_dir()?.join(files::note_name(id));
            let Ok(Some(found)) = files::read(&path) else {
                continue;
            };
            let Some(deleted) = Document::parse(&found.text).meta.deleted else {
                continue;
            };
            if seconds(now) - seconds(deleted) <= limit {
                continue;
            }
            match self.delete_forever(id) {
                Ok(()) => purged += 1,
                Err(error) => tracing::warn!(%id, %error, "could not purge a note"),
            }
        }
        Ok(purged)
    }

    /// Discards a note that has no text, leaving nothing behind. A note with text is refused.
    pub fn remove(&self, id: NoteId) -> Result<(), StoreError> {
        self.settle(&self.notes, id);
        let path = self.note_path(id);
        match files::read(&path) {
            Ok(None) => Ok(()),
            Ok(Some(found)) if Document::parse(&found.text).body.trim().is_empty() => {
                std::fs::remove_file(path)?;
                Ok(())
            }
            Ok(Some(_)) => Err(StoreError::NotEmpty),
            Err(ReadError::Unreadable) => Err(StoreError::Unreadable),
            Err(ReadError::Io(error)) => Err(error.into()),
        }
    }

    /// An id with the same time that neither folder uses.
    pub(super) fn free_id(&self, id: NoteId) -> Option<NoteId> {
        let start = id.to_string();
        let (time, random) = start.rsplit_once('-')?;
        let random = u16::from_str_radix(random, 16).ok()?;
        (1..=u16::MAX)
            .filter_map(|step| {
                format!("{time}-{:04x}", random.wrapping_add(step))
                    .parse()
                    .ok()
            })
            .find(|&next: &NoteId| {
                let name = files::note_name(next);
                !files::exists(&self.notes.join(&name)) && !files::exists(&self.trash.join(&name))
            })
    }
}
