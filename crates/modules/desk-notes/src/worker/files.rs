//! Runs the jobs against the [`Store`].

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};

use tt_core::AppPaths;
use tt_core::convert::LocalTime;
use tt_core::notes::{Document, NoteId};

use super::{DiskNow, Job, Note, Opened, Out, Purpose, Reply, SaveDone, flavor};
use crate::clipboard::{Refusal, System, text_from};
use crate::store::{
    Disk, IoFailure, SaveError, Stamp, Store, StoreError, ids_from, recovery_folder,
};

const BOM: char = '\u{FEFF}';

pub(crate) struct Files<C> {
    paths: AppPaths,
    store: Option<Store>,
    stamps: HashMap<NoteId, Stamp>,
    system: C,
}

fn note(id: NoteId, document: Document) -> Note {
    let plain = !document
        .to_text()
        .trim_start_matches(BOM)
        .starts_with("---");
    Note {
        id,
        document,
        plain,
    }
}

impl<C: System> Files<C> {
    pub(crate) fn new(paths: AppPaths, system: C) -> Self {
        Files {
            paths,
            store: None,
            stamps: HashMap::new(),
            system,
        }
    }

    /// Never panics: a job that does is reported as failed.
    pub(crate) fn run(&mut self, job: Job) -> Out {
        let id = job.note();
        let reply = catch_unwind(AssertUnwindSafe(|| self.reply(job))).unwrap_or_else(|_| {
            tracing::error!("a Desk Notes job panicked");
            Some(Reply::Failed { id })
        });
        let count = self.store.as_ref().map_or(0, Store::count);
        Out { reply, count }
    }

    /// The store, opened on first use and again after a failure.
    fn store(&mut self) -> Result<&Store, StoreError> {
        if self.store.is_none() {
            self.store = Some(Store::open(&self.paths)?);
        }
        self.store.as_ref().ok_or(StoreError::Unreadable)
    }

    fn reply(&mut self, job: Job) -> Option<Reply> {
        Some(match job {
            Job::Open { days, now } => Reply::Opened(self.open(days, now)),
            Job::Save { id, document } => Reply::Saved {
                id,
                result: self.save(id, &document),
            },
            Job::Check { id } => Reply::Checked {
                id,
                disk: self.check(id),
            },
            Job::Adopt { id, stamp } => {
                self.stamps.insert(id, stamp);
                return None;
            }
            Job::Load { id } => Reply::Loaded(self.load(id)),
            Job::Trash { id, document, now } => {
                let (result, external) = match self.trash(id, document, now) {
                    Ok((trashed, external)) => (Ok(trashed), external),
                    Err(error) => (Err(error), false),
                };
                Reply::Trashed {
                    id,
                    result,
                    external,
                }
            }
            Job::Discard { id } => {
                if let Err(error) = self.store().and_then(|store| store.remove(id)) {
                    tracing::warn!(%id, %error, "an empty note stays");
                }
                self.stamps.remove(&id);
                Reply::Discarded
            }
            Job::Restore { id, open } => {
                let restored = self.store().and_then(|store| store.restore(id));
                Reply::Restored {
                    result: restored.and_then(|id| self.load(id)),
                    open,
                }
            }
            Job::DeleteForever { id } => {
                if let Err(error) = self.store().and_then(|store| store.delete_forever(id)) {
                    tracing::warn!(%id, %error, "not deleted");
                }
                Reply::Deleted
            }
            Job::List { days, now } => self.list(days, now),
            Job::SaveLayout(layout) => {
                if let Err(error) = self.store().and_then(|store| store.save_layout(&layout)) {
                    tracing::warn!(%error, "window layout not saved");
                }
                return None;
            }
            Job::Clipboard(purpose) => self.read_clipboard(purpose),
            Job::OpenLink(url) => {
                if self.system.open_link(&url) {
                    return None;
                }
                Reply::LinkFailed
            }
            Job::Copy(text) => Reply::Copied(self.system.write_text(text).map_err(|error| {
                tracing::warn!(%error, "clipboard not written");
                Refusal::Busy
            })),
        })
    }

    fn read_clipboard(&mut self, purpose: Purpose) -> Reply {
        Reply::Clipboard {
            purpose,
            result: text_from(self.system.read(), flavor(purpose)),
        }
    }

    fn tidy_trash(&mut self, days: u32, now: LocalTime) {
        let tidied = self.store().and_then(|store| {
            store.date_trash(now)?;
            store.purge(days, now)
        });
        if let Err(error) = tidied {
            tracing::warn!(%error, "trash not purged");
        }
    }

    fn open(&mut self, days: u32, now: LocalTime) -> Result<Opened, StoreError> {
        let folder = recovery_folder(&self.paths);
        let imported = self.store()?.import_recovery(&folder);
        self.tidy_trash(days, now);
        let mut layout = self.store()?.load_layout().unwrap_or_else(|error| {
            tracing::warn!(%error, "window layout not read");
            Default::default()
        });
        // A version that came back under a new name has to be seen.
        let recovered = !imported.received.is_empty();
        for id in imported.received {
            layout.notes.entry(id).or_default().open = true;
        }
        let open: Vec<NoteId> = layout
            .notes
            .iter()
            .filter(|(_, state)| state.open)
            .map(|(id, _)| *id)
            .collect();
        let notes = open
            .into_iter()
            .filter_map(|id| self.load(id).ok())
            .collect();
        let stuck = imported.stuck.into_iter();
        Ok(Opened {
            layout,
            notes,
            recovered,
            stuck: stuck.map(|(id, document)| note(id, document)).collect(),
        })
    }

    fn load(&mut self, id: NoteId) -> Result<Note, StoreError> {
        let loaded = self.store()?.load(id)?;
        self.stamps.insert(id, loaded.stamp);
        Ok(note(id, loaded.document))
    }

    fn save(&mut self, id: NoteId, document: &Document) -> Result<SaveDone, IoFailure> {
        let expected = self.stamps.get(&id).copied();
        let store = self.store().map_err(failure)?;
        let mut result = store.save(id, document, expected);
        if result == Err(SaveError::Missing) {
            result = store.save(id, document, None);
        }
        match result {
            Ok(stamp) => {
                self.stamps.insert(id, stamp);
                Ok(SaveDone::Done)
            }
            Err(SaveError::Io(error)) => Err(error),
            Err(SaveError::Conflict | SaveError::Missing) => {
                self.save_elsewhere(id, document, expected.is_some())
            }
        }
    }

    /// The file holds something else: leave it and give this text a note of its own.
    fn save_elsewhere(
        &mut self,
        id: NoteId,
        document: &Document,
        external: bool,
    ) -> Result<SaveDone, IoFailure> {
        let store = self.store().map_err(failure)?;
        // The same text is already there: nothing to keep apart.
        if let Ok(found) = store.load(id)
            && found.document == *document
        {
            self.stamps.insert(id, found.stamp);
            return Ok(SaveDone::Done);
        }
        for next in ids_from(id).skip(1) {
            if store.exists(next) {
                continue;
            }
            match store.save(next, document, None) {
                Ok(stamp) => {
                    self.stamps.remove(&id);
                    self.stamps.insert(next, stamp);
                    return Ok(SaveDone::Moved { id: next, external });
                }
                Err(SaveError::Io(error)) => return Err(error),
                Err(SaveError::Conflict | SaveError::Missing) => {}
            }
        }
        Err(IoFailure::Other(std::io::ErrorKind::AlreadyExists))
    }

    fn check(&mut self, id: NoteId) -> DiskNow {
        let Some(stamp) = self.stamps.get(&id).copied() else {
            return DiskNow::Same;
        };
        let Ok(store) = self.store() else {
            return DiskNow::Unreadable;
        };
        match store.check(id, &stamp) {
            Disk::Same => DiskNow::Same,
            Disk::Missing => DiskNow::Missing,
            Disk::Unreadable => DiskNow::Unreadable,
            // The old stamp stays until the UI takes the new content over.
            Disk::Changed => match store.load(id) {
                Ok(loaded) => DiskNow::Changed {
                    note: note(id, loaded.document),
                    stamp: loaded.stamp,
                },
                Err(_) => DiskNow::Unreadable,
            },
        }
    }

    /// The newest text is saved first; if it cannot be, nothing is moved.
    fn trash(
        &mut self,
        id: NoteId,
        document: Option<Document>,
        now: LocalTime,
    ) -> Result<(NoteId, bool), StoreError> {
        let (id, external) = match document {
            None => (id, false),
            Some(document) => match self.save(id, &document).map_err(StoreError::Io)? {
                SaveDone::Done => (id, false),
                SaveDone::Moved { id, external } => (id, external),
            },
        };
        let trashed = self.store()?.move_to_trash(id, now)?;
        self.stamps.remove(&id);
        Ok((trashed, external))
    }

    fn list(&mut self, days: u32, now: LocalTime) -> Reply {
        self.tidy_trash(days, now);
        let listed = self.store().map(|store| {
            let notes = store.list().unwrap_or_default();
            let trash = store.trash().unwrap_or_default();
            (notes, trash)
        });
        let (notes, trash) = listed.unwrap_or_default();
        Reply::Listed { notes, trash }
    }
}

fn failure(error: StoreError) -> IoFailure {
    match error {
        StoreError::Io(failure) => failure,
        _ => IoFailure::Other(std::io::ErrorKind::Other),
    }
}
