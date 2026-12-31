//! Making notes, putting windows on screen, hiding them and All notes.

use tt_core::notes::place::{self, Rect};
use tt_core::notes::{Meta, NoteId};

use super::{Busy, Desktop, Engine, Io, ListSurface, Note, Row, Surface, View};
use crate::store::{Entry, EntryState};
use crate::worker::{self, Job, Purpose};

/// What a new checklist starts with.
pub(crate) const CHECKLIST: &str = "- [ ] ";
/// Moves the layout write after a burst of window moves.
const LAYOUT_DELAY: std::time::Duration = std::time::Duration::from_millis(500);

/// Four hex digits that differ between notes made in the same second.
fn random() -> u16 {
    use std::hash::{BuildHasher, RandomState};
    RandomState::new().hash_one(0u8) as u16
}

impl<D: Desktop, I: Io> Engine<D, I> {
    pub(crate) fn new_note(&mut self) {
        self.create(String::new(), "");
    }

    pub(crate) fn new_checklist(&mut self) {
        self.create(CHECKLIST.to_owned(), CHECKLIST);
    }

    pub(crate) fn note_from_clipboard(&mut self) {
        self.io.post(Job::Clipboard(Purpose::NewNote));
    }

    /// Opens a note near the cursor, ready to type. Text beyond the template is saved at once.
    pub(super) fn create(&mut self, body: String, template: &str) {
        let now = self.desktop.now();
        let id = NoteId::new(now, random());
        let meta = Meta::new(now, self.options.color, self.options.text_size);
        let previous = self.desktop.foreground();
        let instant = self.desktop.instant();
        let mut note = Note::new(id, body, meta, instant);
        note.template = template.to_owned();
        note.last_text = None;
        note.remember_text();
        note.previous = previous;
        if note.has_text() {
            note.changed(instant);
        }
        let serial = self.insert(note);
        self.show(serial, true, true);
        self.save(serial);
        self.desktop.status_changed();
    }

    pub(super) fn insert(&mut self, note: Note<D::Note>) -> u64 {
        self.next_serial += 1;
        self.layout.notes.entry(note.id).or_default().open = true;
        self.notes.insert(self.next_serial, note);
        self.mark_layout();
        self.next_serial
    }

    pub(super) fn mark_layout(&mut self) {
        let due = self.desktop.instant() + LAYOUT_DELAY;
        self.layout_due.get_or_insert(due);
    }

    /// Creates the window of a note that has none.
    pub(super) fn show(&mut self, serial: u64, activate: bool, editing: bool) {
        self.monitors = self.desktop.monitors();
        let cursor = self.desktop.cursor();
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if note.window.is_some() {
            return;
        }
        let state = self.layout.notes.entry(note.id).or_default();
        note.pinned = state.pinned;
        note.rolled = state.rolled;
        let stored = state.position.as_ref();
        let rect: Option<Rect> = match stored {
            Some(stored) => place::place(stored, &self.monitors),
            None => place::near_cursor(cursor, &self.monitors),
        };
        note.rect = rect.unwrap_or_default();
        if state.position.is_none() {
            state.position = place::store(note.rect, &self.monitors);
        }
        let view = View {
            text: note.body.clone(),
            color: note.meta.color,
            text_size: note.size,
            pinned: note.pinned,
            rolled: note.rolled,
            rect: note.rect,
            editing,
            activate,
            not_saved: note.not_saved(),
        };
        match self.desktop.open_note(serial, view) {
            Ok(window) => note.window = Some(window),
            Err(error) => {
                tracing::error!(%error, "note window not opened");
                self.desktop.notice("The note couldn't be opened.");
                self.set_aside(serial);
            }
        }
    }

    /// Leaves a note whose window cannot be made alone for this session: its file stays as it
    /// is, and it shows as unreadable. A note with text no file has stays, to be saved.
    fn set_aside(&mut self, serial: u64) {
        let Some(note) = self.notes.get(&serial) else {
            return;
        };
        if !note.has_file || note.dirty() || note.busy.is_some() {
            return;
        }
        self.broken.push(note.id);
        self.notes.remove(&serial);
        self.refresh_list();
    }

    /// Brings an open note to the front. One that was on its way out stays after all, unless
    /// it is already being moved to Trash.
    pub(super) fn reopen(&mut self, serial: u64) {
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if matches!(note.busy, Some(Busy::Trash { .. })) {
            return;
        }
        if note.closing.take().is_some()
            && let Some(state) = self.layout.notes.get_mut(&note.id)
        {
            state.open = true;
        }
        self.show(serial, true, false);
        if let Some(window) = self.notes.get(&serial).and_then(|n| n.window.as_ref()) {
            window.focus();
        }
    }

    /// Shows all if any open note is hidden, else saves and hides all.
    pub(crate) fn toggle_all(&mut self) {
        if self.notes.is_empty() {
            return;
        }
        let show = self.any_hidden();
        self.layout.all_hidden = !show;
        self.mark_layout();
        let serials: Vec<u64> = self
            .notes
            .iter()
            .filter(|(_, n)| n.closing.is_none())
            .map(|(serial, _)| *serial)
            .collect();
        for serial in serials {
            if show {
                self.show(serial, false, false);
            } else {
                self.read_window(serial);
                if let Some(note) = self.notes.get_mut(&serial) {
                    note.window = None;
                }
                self.save(serial);
            }
        }
        if show {
            // The last one takes the keyboard; the others only come forward.
            for window in self.notes.values().filter_map(|n| n.window.as_ref()) {
                window.focus();
            }
        }
        self.desktop.status_changed();
    }

    /// Removes a note from the screen for good; its file is as it should be.
    pub(super) fn forget(&mut self, serial: u64) {
        if let Some(note) = self.notes.remove(&serial) {
            if let Some(state) = self.layout.notes.get_mut(&note.id) {
                state.open = false;
            }
            self.mark_layout();
            self.refresh_list();
            self.desktop.status_changed();
        }
    }

    pub(crate) fn all_notes(&mut self) {
        if self.list.is_none() {
            match self.desktop.open_list() {
                Ok(list) => self.list = Some(list),
                Err(error) => {
                    tracing::error!(%error, "All notes not opened");
                    return;
                }
            }
        }
        if let Some(list) = &self.list {
            list.focus();
        }
        // Edits made elsewhere show up now.
        let files: Vec<NoteId> = self
            .notes
            .values()
            .filter(|n| n.has_file)
            .map(|n| n.id)
            .collect();
        for id in files {
            self.io.post(Job::Check { id });
        }
        self.refresh_list();
    }

    pub(super) fn refresh_list(&mut self) {
        if self.list.is_some() && !self.stopping {
            self.io.post(Job::List {
                days: self.options.trash_days,
                now: self.desktop.now(),
            });
        }
    }

    fn row(&self, entry: Entry) -> Row {
        let state = self.layout.notes.get(&entry.id);
        let mut row = Row {
            id: entry.id,
            color: self.options.color,
            title: "Can't read this note.".to_owned(),
            second: String::new(),
            progress: None,
            edited: entry.modified,
            open: self.serial_of(entry.id).is_some(),
            pinned: state.is_some_and(|s| s.pinned),
            unreadable: true,
            body: String::new(),
        };
        if let EntryState::Readable {
            meta,
            summary,
            body,
        } = entry.state
            && !self.broken.contains(&entry.id)
        {
            row.color = meta.color;
            row.title = summary.title;
            row.second = summary.second;
            row.progress = summary.progress;
            row.unreadable = false;
            row.body = body;
        }
        row
    }

    pub(super) fn listed(&mut self, notes: Vec<Entry>, trash: Vec<Entry>) {
        let notes: Vec<Row> = notes.into_iter().map(|e| self.row(e)).collect();
        let trash: Vec<Row> = trash.into_iter().map(|e| self.row(e)).collect();
        if let Some(list) = &self.list {
            list.set_rows(notes);
            list.set_trash(trash, self.options.trash_days);
        }
    }

    /// A note read from disk, not yet on screen.
    pub(super) fn adopt(&mut self, loaded: worker::Note) -> u64 {
        let instant = self.desktop.instant();
        let mut meta = loaded.document.meta;
        let size = if loaded.plain {
            self.options.text_size
        } else {
            meta.text_size
        };
        if loaded.plain {
            meta.color = Default::default();
        }
        let mut note = Note::new(loaded.id, loaded.document.body, meta, instant);
        note.plain = loaded.plain;
        note.size = size;
        note.has_file = true;
        self.insert(note)
    }
}
