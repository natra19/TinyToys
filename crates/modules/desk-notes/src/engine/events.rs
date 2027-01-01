//! What the user does in a note window and in All notes.

use tt_core::notes::place;

use super::{Desktop, Engine, Io, ListEvent, NoteEvent, Surface};
use crate::clipboard::Refusal;
use crate::links;
use crate::worker::{Job, Purpose};

pub(super) const BAD_LINK: &str = "Can't open this link.";

impl<D: Desktop, I: Io> Engine<D, I> {
    pub(crate) fn note_event(&mut self, serial: u64, event: NoteEvent) {
        let now = self.desktop.instant();
        // A window that is gone may still have events on the way.
        let Some(note) = self.notes.get_mut(&serial).filter(|n| n.window.is_some()) else {
            return;
        };
        let window = note.window.as_ref();
        match event {
            // Which view is shown matters to the window only.
            NoteEvent::Editing(_) => {}
            NoteEvent::TextChanged(text) => note.take_text(text, now),
            NoteEvent::TooLarge => self.desktop.notice(Refusal::TooLarge.message()),
            NoteEvent::Focused => {
                if note.has_file {
                    self.io.post(Job::Check { id: note.id });
                }
            }
            NoteEvent::Blurred => {
                note.previous = None;
                self.save(serial);
            }
            NoteEvent::Moved(rect) => self.moved(serial, rect),
            NoteEvent::Pin(pinned) => {
                note.pinned = pinned;
                if let Some(window) = window {
                    window.set_pinned(pinned);
                }
                self.layout.notes.entry(note.id).or_default().pinned = pinned;
                self.mark_layout();
            }
            NoteEvent::Roll(rolled) => {
                note.rolled = rolled;
                if let Some(window) = window {
                    window.set_rolled(rolled);
                }
                self.layout.notes.entry(note.id).or_default().rolled = rolled;
                self.mark_layout();
            }
            NoteEvent::Color(color) => {
                if note.plain {
                    note.meta.text_size = note.size;
                    note.plain = false;
                }
                note.meta.color = color;
                if let Some(window) = window {
                    window.set_color(color);
                }
                note.changed(now);
                self.save(serial);
            }
            NoteEvent::TextSize(size) => {
                let size = size.clamp(tt_core::notes::MIN_TEXT_SIZE, tt_core::notes::MAX_TEXT_SIZE);
                note.plain = false;
                note.size = size;
                note.meta.text_size = size;
                if let Some(window) = window {
                    window.set_text_size(size);
                }
                note.changed(now);
                self.save(serial);
            }
            NoteEvent::Close => self.close(serial),
            NoteEvent::Delete => self.delete(serial),
            NoteEvent::New => self.new_note(),
            NoteEvent::NewChecklist => self.new_checklist(),
            NoteEvent::CopyAll => {
                let body = note.body.clone();
                self.io.post(Job::Copy(body));
            }
            NoteEvent::AllNotes => self.all_notes(),
            NoteEvent::Settings => self.desktop.open_settings(),
            NoteEvent::PasteWanted => self.io.post(Job::Clipboard(Purpose::Paste(serial))),
            NoteEvent::OpenLink(url) => {
                if links::allowed(&url) {
                    self.io.post(Job::OpenLink(url));
                } else {
                    self.desktop.notice(BAD_LINK);
                }
            }
            NoteEvent::EscapeToPrevious => {
                let own = window.and_then(|w| w.window_id());
                self.desktop.return_focus(own, note.previous);
            }
        }
    }

    /// The user moved or resized a window. Moves Windows makes while monitors change are not
    /// recorded, so that a note returns when its monitor does.
    fn moved(&mut self, serial: u64, rect: place::Rect) {
        if self.desktop.monitors() != self.monitors {
            return;
        }
        let Some(note) = self.notes.get_mut(&serial) else {
            return;
        };
        if rect == note.rect {
            return;
        }
        note.rect = rect;
        // The window reports the size of the unrolled note, also while rolled up.
        if let Some(stored) = place::store(rect, &self.monitors) {
            self.layout.notes.entry(note.id).or_default().position = Some(stored);
        }
        self.mark_layout();
    }

    pub(crate) fn display_changed(&mut self) {
        self.monitors = self.desktop.monitors();
        for note in self.notes.values_mut() {
            let Some(window) = &note.window else {
                continue;
            };
            let stored = self
                .layout
                .notes
                .get(&note.id)
                .and_then(|s| s.position.as_ref());
            let rect = match stored {
                Some(stored) => place::place(stored, &self.monitors),
                None => Some(place::keep_reachable(note.rect, &self.monitors)),
            };
            if let Some(rect) = rect {
                note.rect = rect;
                window.set_rect(rect);
            }
        }
    }

    pub(crate) fn appearance_changed(&mut self) {
        // A moved or hidden taskbar changes work areas without a display change.
        if self.desktop.monitors() != self.monitors {
            self.display_changed();
        }
        let appearance = self.desktop.appearance();
        for window in self.notes.values().filter_map(|n| n.window.as_ref()) {
            window.set_appearance(&appearance);
        }
        if let Some(list) = &self.list {
            super::ListSurface::set_appearance(list, &appearance);
        }
    }

    pub(crate) fn list_event(&mut self, event: ListEvent) {
        match event {
            ListEvent::Open(id) => match self.serial_of(id) {
                Some(serial) => self.reopen(serial),
                None => self.io.post(Job::Load { id }),
            },
            ListEvent::Delete(id) => self.delete_note(id),
            ListEvent::Restore(id) => self.io.post(Job::Restore { id, open: false }),
            ListEvent::DeleteForever(id) => self.io.post(Job::DeleteForever { id }),
            ListEvent::New => self.new_note(),
            ListEvent::Settings => self.desktop.open_settings(),
            ListEvent::Closed => self.list = None,
        }
    }
}
