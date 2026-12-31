//! The behaviour of Desk Notes, on the UI thread. No IO and no windows of its own: files go to
//! the worker through [`Io`], windows come from a [`Desktop`]. Time only passes through
//! [`Desktop::instant`], and the owner calls [`Engine::tick`] at [`Engine::next_deadline`].

mod events;
mod note;
mod open;
mod replies;
mod save;
mod surface;

use std::collections::BTreeMap;
use std::time::Instant;

use tt_core::notes::place::Monitor;
use tt_core::notes::{NoteColor, NoteId};

use crate::store::Layout;
use crate::worker::Job;

use note::{Busy, Closing, Note};

pub(crate) use surface::{Desktop, Io, ListEvent, ListSurface, NoteEvent, Row, Surface, View};

/// The settings that shape new notes and Trash.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Options {
    pub color: NoteColor,
    pub text_size: u8,
    pub trash_days: u32,
}

pub(crate) struct Engine<D: Desktop, I: Io> {
    pub(crate) desktop: D,
    pub(crate) io: I,
    options: Options,
    /// The notes that are open, shown or hidden, by the serial their window carries.
    notes: BTreeMap<u64, Note<D::Note>>,
    next_serial: u64,
    list: Option<D::List>,
    layout: Layout,
    /// The saved layout has been read; only then may it be written.
    opened: bool,
    /// The start job has not answered yet.
    opening: bool,
    layout_due: Option<Instant>,
    monitors: Vec<Monitor>,
    /// Notes outside Trash, from the last reply.
    count: usize,
    last_deleted: Option<NoteId>,
    /// Notes whose window could not be made; not tried again until the next start.
    broken: Vec<NoteId>,
    stopping: bool,
}

impl<D: Desktop, I: Io> Engine<D, I> {
    pub(crate) fn new(desktop: D, io: I, options: Options) -> Self {
        let monitors = desktop.monitors();
        let mut engine = Engine {
            desktop,
            io,
            options,
            notes: BTreeMap::new(),
            next_serial: 0,
            list: None,
            layout: Layout::default(),
            opened: false,
            opening: true,
            layout_due: None,
            monitors,
            count: 0,
            last_deleted: None,
            broken: Vec::new(),
            stopping: false,
        };
        engine.io.post(Job::Open {
            days: options.trash_days,
            now: engine.desktop.now(),
        });
        engine
    }

    pub(crate) fn set_options(&mut self, options: Options) {
        self.options = options;
    }

    /// The line for the Overview and the page header.
    pub(crate) fn status(&self) -> String {
        let open = self.notes.values().filter(|n| n.closing.is_none()).count();
        let count = self.count.max(open);
        match (count, open) {
            (0, _) => "No notes yet".to_owned(),
            _ if self.all_hidden() => "All notes hidden".to_owned(),
            (1, open) => format!("1 note, {open} open"),
            (count, open) => format!("{count} notes, {open} open"),
        }
    }

    /// Whether all notes were hidden and still are.
    pub(crate) fn all_hidden(&self) -> bool {
        self.layout.all_hidden && self.any_hidden()
    }

    /// An open note has no window.
    pub(crate) fn any_hidden(&self) -> bool {
        self.notes
            .values()
            .any(|n| n.window.is_none() && n.closing.is_none())
    }

    #[cfg(test)]
    pub(crate) fn windows(&self) -> Vec<&D::Note> {
        self.notes
            .values()
            .filter_map(|n| n.window.as_ref())
            .collect()
    }

    fn serial_of(&self, id: NoteId) -> Option<u64> {
        self.notes
            .iter()
            .find(|(_, note)| note.id == id)
            .map(|(serial, _)| *serial)
    }
}

#[cfg(test)]
mod tests;
