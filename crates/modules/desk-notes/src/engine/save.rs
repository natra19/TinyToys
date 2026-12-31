//! Autosave, closing, deleting and stopping. Every path keeps the text until a file has it.

use std::time::{Duration, Instant};

use tt_core::notes::{Document, NoteId};

use super::{Busy, Closing, Desktop, Engine, Io, Surface};
use crate::worker::Job;

impl<D: Desktop, I: Io> Engine<D, I> {
    /// Sends the note to the worker if it has unsaved text and no job there.
    pub(super) fn save(&mut self, serial: u64) {
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if note.busy.is_some() || !note.needs_save() {
            return;
        }
        note.busy = Some(Busy::Save {
            revision: note.revision,
        });
        self.io.post(Job::Save {
            id: note.id,
            document: note.document(),
        });
    }

    /// Reads the text of a note's window. Every path that drops a window or saves everything
    /// does this first: an edit whose event has not arrived would be lost.
    pub(super) fn read_window(&mut self, serial: u64) {
        let now = self.desktop.instant();
        if let Some(note) = self.notes.get_mut(&serial)
            && let Some(window) = &note.window
        {
            let text = window.text();
            note.take_text(text, now);
        }
    }

    fn read_windows(&mut self) {
        let serials: Vec<u64> = self.notes.keys().copied().collect();
        for serial in serials {
            self.read_window(serial);
        }
    }

    /// Does what a note that is on its way out still needs.
    pub(super) fn advance(&mut self, serial: u64) {
        let Some(note) = self.notes.get(&serial) else {
            return;
        };
        if note.busy.is_some() {
            return;
        }
        match note.closing {
            None => {}
            Some(Closing::Close) if note.needs_save() => self.save(serial),
            Some(Closing::Close) => self.forget(serial),
            Some(Closing::Delete) => self.trash(serial, true),
            Some(Closing::Emptied) => self.trash(serial, false),
        }
    }

    /// Moves the note to Trash with its newest text, or its last one if it was emptied.
    fn trash(&mut self, serial: u64, undo: bool) {
        let now = self.desktop.now();
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if !note.has_file && !note.has_text() && note.last_text.is_none() {
            return self.forget(serial);
        }
        let emptied = note.emptied();
        let document = note.last_document();
        let write = note.dirty() || !note.has_file || emptied;
        note.busy = Some(Busy::Trash { undo });
        self.io.post(Job::Trash {
            id: note.id,
            document: write.then_some(document),
            now,
        });
    }

    pub(super) fn close(&mut self, serial: u64) {
        self.read_window(serial);
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        note.window = None;
        note.closing = Some(if note.has_text() {
            Closing::Close
        } else if note.last_text.is_some() {
            Closing::Emptied
        } else {
            // Never had text: nothing is kept.
            if note.has_file {
                self.io.post(Job::Discard { id: note.id });
            }
            return self.forget(serial);
        });
        self.advance(serial);
    }

    pub(super) fn delete(&mut self, serial: u64) {
        self.read_window(serial);
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        note.window = None;
        note.closing = Some(Closing::Delete);
        self.advance(serial);
        self.desktop.status_changed();
    }

    pub(crate) fn delete_note(&mut self, id: NoteId) {
        match self.serial_of(id) {
            Some(serial) => self.delete(serial),
            None => self.io.post(Job::Trash {
                id,
                document: None,
                now: self.desktop.now(),
            }),
        }
    }

    pub(crate) fn undo_delete(&mut self) {
        if let Some(id) = self.last_deleted.take() {
            self.io.post(Job::Restore { id, open: true });
        }
    }

    /// The earliest moment at which [`Engine::tick`] has work.
    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        let layout = self.layout_due.filter(|_| self.opened);
        self.notes
            .values()
            .filter_map(|n| n.deadline())
            .chain(layout)
            .min()
    }

    pub(crate) fn tick(&mut self) {
        let now = self.desktop.instant();
        let due: Vec<u64> = self
            .notes
            .iter()
            .filter(|(_, n)| n.deadline().is_some_and(|at| at <= now))
            .map(|(serial, _)| *serial)
            .collect();
        for serial in due {
            self.save(serial);
        }
        if self.layout_due.is_some_and(|at| at <= now) {
            self.save_layout();
        }
    }

    fn save_layout(&mut self) {
        if self.opened && self.layout_due.take().is_some() {
            self.io.post(Job::SaveLayout(self.layout.clone()));
        }
    }

    /// Saves everything now and waits at most `timeout`. Returns what no file has.
    pub(crate) fn flush(&mut self, timeout: Duration) -> Vec<(NoteId, Document)> {
        self.read_windows();
        let serials: Vec<u64> = self.notes.keys().copied().collect();
        for serial in serials {
            self.save(serial);
        }
        let end = Instant::now() + timeout;
        loop {
            // Text typed while a save was under way goes out next; a failed save does not.
            let serials: Vec<u64> = self.notes.keys().copied().collect();
            for serial in serials {
                if self.notes.get(&serial).is_some_and(|n| n.retry.is_none()) {
                    self.save(serial);
                }
            }
            if !self.opening && self.notes.values().all(|n| n.busy.is_none()) {
                break;
            }
            let left = end.saturating_duration_since(Instant::now());
            let Some(out) = self.io.wait(left) else {
                break;
            };
            self.receive(out);
        }
        self.save_layout();
        self.notes
            .values()
            .filter_map(|n| {
                if n.needs_save() {
                    Some((n.id, n.document()))
                } else {
                    // An emptied note that could not go to Trash.
                    (n.retry.is_some() && n.emptied()).then(|| (n.id, n.last_document()))
                }
            })
            .collect()
    }

    /// A note left empty counts as closed: its last text goes to Trash.
    fn close_emptied(&mut self) {
        self.read_windows();
        let emptied: Vec<u64> = self
            .notes
            .iter()
            .filter(|(_, n)| n.has_file && n.emptied() && n.closing.is_none())
            .map(|(serial, _)| *serial)
            .collect();
        for serial in emptied {
            self.close(serial);
        }
    }

    /// Saves and closes every window. Returns what no file has.
    pub(crate) fn shutdown(&mut self, timeout: Duration) -> Vec<(NoteId, Document)> {
        self.stopping = true;
        self.close_emptied();
        let unsaved = self.flush(timeout);
        self.list = None;
        for note in self.notes.values_mut() {
            note.window = None;
        }
        unsaved
    }
}
