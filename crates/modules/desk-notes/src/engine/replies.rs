//! What the worker reports.

use tt_core::notes::{NoteId, TooLarge};

use super::{Busy, Closing, Desktop, Engine, Io, Surface};
use crate::clipboard::Refusal;
use crate::store::StoreError;
use crate::worker::{DiskNow, Job, Note, Opened, Out, Purpose, Reply, SaveDone};

const CONFLICT: &str = "The file changed. Your text was saved as a new note.";
const UNREADABLE: &str = "Can't read this note.";
const RECOVERED: &str = "Unsaved text from before was added to your notes.";

impl<D: Desktop, I: Io> Engine<D, I> {
    pub(crate) fn receive(&mut self, out: Out) {
        if self.count != out.count {
            self.count = out.count;
            self.desktop.status_changed();
        }
        let Some(reply) = out.reply else {
            return;
        };
        match reply {
            Reply::Opened(opened) => self.opened(opened),
            Reply::Saved { id, result } => match result {
                Ok(done) => self.saved(id, done),
                Err(error) => {
                    tracing::warn!(%id, %error, "note not saved");
                    self.not_saved(id);
                }
            },
            Reply::Checked { id, disk } => self.checked(id, disk),
            Reply::Loaded(loaded) => self.loaded(loaded),
            Reply::Trashed {
                id,
                result,
                external,
            } => {
                if external {
                    self.desktop.notice(CONFLICT);
                }
                self.trashed(id, result);
            }
            Reply::Restored { result, open } => {
                match result {
                    Ok(note) if open => self.loaded(Ok(note)),
                    Ok(_) => {}
                    Err(error) => {
                        tracing::warn!(%error, "not restored");
                        self.desktop.notice("The note couldn't be restored.");
                    }
                }
                self.refresh_list();
            }
            Reply::Discarded | Reply::Deleted => self.refresh_list(),
            Reply::Listed { notes, trash } => self.listed(notes, trash),
            Reply::Clipboard { purpose, result } => self.clipboard(purpose, result),
            Reply::Copied(result) => {
                if let Err(refusal) = result {
                    self.desktop.notice(refusal.message());
                }
            }
            Reply::LinkFailed => self.desktop.notice(super::events::BAD_LINK),
            Reply::Failed { id } => {
                if let Some(id) = id {
                    self.not_saved(id);
                }
            }
        }
    }

    fn opened(&mut self, opened: Result<Opened, StoreError>) {
        self.opening = false;
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => {
                tracing::error!(%error, "notes folder not opened");
                self.desktop.notice("Can't open the notes folder.");
                return;
            }
        };
        // What happened since the start wins over what was saved.
        let mine = std::mem::replace(&mut self.layout, opened.layout);
        self.layout.notes.extend(mine.notes);
        self.opened = true;
        for note in opened.notes {
            if self.serial_of(note.id).is_none() {
                let serial = self.adopt(note);
                if !self.layout.all_hidden && !self.stopping {
                    self.show(serial, false, false);
                }
            }
        }
        for note in opened.stuck {
            self.hold(note);
        }
        if opened.recovered {
            self.desktop.notice(RECOVERED);
        }
        self.desktop.status_changed();
    }

    /// Takes on recovered text that has no file yet: it is shown and saved like typed text.
    fn hold(&mut self, note: Note) {
        let now = self.desktop.instant();
        let serial = self.adopt(note);
        if let Some(note) = self.notes.get_mut(&serial) {
            note.has_file = false;
            note.changed(now);
        }
        if !self.layout.all_hidden && !self.stopping {
            self.show(serial, false, false);
        }
        self.save(serial);
    }

    fn loaded(&mut self, loaded: Result<Note, StoreError>) {
        if self.stopping {
            return;
        }
        let serial = match loaded {
            Ok(note) if self.broken.contains(&note.id) => {
                self.desktop.notice(UNREADABLE);
                return;
            }
            Ok(note) => self.serial_of(note.id).unwrap_or_else(|| self.adopt(note)),
            Err(error) => {
                tracing::warn!(%error, "note not loaded");
                self.desktop.notice(UNREADABLE);
                return;
            }
        };
        self.show(serial, true, false);
        if let Some(window) = self.notes.get(&serial).and_then(|n| n.window.as_ref()) {
            window.focus();
        }
        self.desktop.status_changed();
        self.refresh_list();
    }

    fn saved(&mut self, id: NoteId, done: SaveDone) {
        let now = self.desktop.instant();
        let Some(serial) = self.serial_of(id) else {
            return;
        };
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        let Some(Busy::Save { revision }) = note.busy.take() else {
            return;
        };
        let new_file = !note.has_file;
        note.has_file = true;
        note.saved = revision;
        note.dirty_since = note.dirty().then_some(now);
        if note.retry.take().is_some()
            && let Some(window) = &note.window
        {
            window.set_not_saved(false);
        }
        if let SaveDone::Moved { id: new, external } = done {
            note.id = new;
            if let Some(state) = self.layout.notes.remove(&id) {
                self.layout.notes.insert(new, state);
            }
            self.mark_layout();
            if external {
                self.desktop.notice(CONFLICT);
            }
        }
        // The layout only keeps notes that have a file.
        if new_file {
            self.mark_layout();
        }
        self.refresh_list();
        self.advance(serial);
    }

    /// The text stays, is shown and is tried again.
    fn not_saved(&mut self, id: NoteId) {
        let now = self.desktop.instant();
        let Some(serial) = self.serial_of(id) else {
            return;
        };
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if note.busy.take().is_none() {
            return;
        }
        note.failed(now);
        note.closing = None;
        match &note.window {
            Some(window) => window.set_not_saved(true),
            // A window that was closed or hidden comes back to say so.
            None if !self.stopping => self.show(serial, false, false),
            None => {}
        }
    }

    fn trashed(&mut self, id: NoteId, result: Result<NoteId, StoreError>) {
        let serial = self.serial_of(id);
        let busy = serial
            .and_then(|s| self.notes.get_mut(&s))
            .and_then(|n| n.busy.take());
        let undo = !matches!(busy, Some(Busy::Trash { undo: false }));
        match result {
            Ok(trashed) => {
                if let Some(serial) = serial {
                    self.forget(serial);
                }
                if undo && !self.stopping {
                    self.last_deleted = Some(trashed);
                    self.desktop.notice_undo("Note deleted");
                }
                self.refresh_list();
            }
            Err(error) => {
                tracing::warn!(%id, %error, "note not moved to the trash");
                let Some(serial) = serial else {
                    self.desktop.notice("The note couldn't be deleted.");
                    return;
                };
                let now = self.desktop.instant();
                if let Some(note) = self.notes.get_mut(&serial) {
                    note.closing = None;
                    if note.needs_save() || !note.has_file || note.emptied() {
                        note.failed(now);
                    }
                }
                if !self.stopping {
                    self.show(serial, false, false);
                    self.desktop.notice("The note couldn't be deleted.");
                }
            }
        }
    }

    fn checked(&mut self, id: NoteId, disk: DiskNow) {
        let Some(serial) = self.serial_of(id) else {
            return;
        };
        // an edit on its way counts as unsaved, and the reload must not overwrite it
        self.read_window(serial);
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        let unsaved = note.dirty() || note.busy.is_some();
        match disk {
            DiskNow::Same => {}
            DiskNow::Unreadable => self.desktop.notice(UNREADABLE),
            // The save finds out: a deleted file is written again, a changed one is kept.
            DiskNow::Missing | DiskNow::Changed { .. } if unsaved => self.save(serial),
            DiskNow::Missing => {
                if note.closing != Some(Closing::Delete) {
                    self.forget(serial);
                }
            }
            DiskNow::Changed {
                note: loaded,
                stamp,
            } => {
                note.body = loaded.document.body;
                note.meta = loaded.document.meta;
                note.plain = loaded.plain;
                note.size = if loaded.plain {
                    self.options.text_size
                } else {
                    note.meta.text_size
                };
                note.last_text = None;
                note.template.clear();
                note.remember_text();
                if let Some(window) = &note.window {
                    window.set_text(&note.body);
                    window.set_color(note.meta.color);
                    window.set_text_size(note.size);
                }
                self.io.post(Job::Adopt { id, stamp });
                self.refresh_list();
            }
        }
    }

    fn clipboard(&mut self, purpose: Purpose, result: Result<String, Refusal>) {
        if self.stopping {
            return;
        }
        let text = match result {
            Ok(text) => text,
            Err(refusal) => return self.desktop.notice(refusal.message()),
        };
        match purpose {
            Purpose::NewNote => self.create(text, ""),
            Purpose::Paste(serial) => {
                let window = self.notes.get(&serial).and_then(|n| n.window.as_ref());
                if window.is_some_and(|w| w.insert_text(&text) == Err(TooLarge)) {
                    self.desktop.notice(Refusal::TooLarge.message());
                }
            }
        }
    }
}
