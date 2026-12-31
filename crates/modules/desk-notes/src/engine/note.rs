//! One open note as the engine knows it.

use std::time::{Duration, Instant};

use tt_core::notes::place::Rect;
use tt_core::notes::{Document, Meta, NoteId};

/// Saved this long after typing stops.
const IDLE: Duration = Duration::from_millis(500);
/// And at least this often while typing.
const LONGEST: Duration = Duration::from_secs(5);
const LONGEST_RETRY: Duration = Duration::from_secs(30);

/// Why the note is on its way out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Closing {
    Close,
    Delete,
    /// Closed after all its text was removed.
    Emptied,
}

/// The job of this note the worker has; never more than one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Busy {
    Save { revision: u64 },
    Trash { undo: bool },
}

pub(super) struct Note<W> {
    pub id: NoteId,
    pub window: Option<W>,
    pub body: String,
    pub meta: Meta,
    /// The file has no front matter, and stays that way until colour or size change.
    pub plain: bool,
    pub size: u8,
    /// What a new note started with; it does not count as text.
    pub template: String,
    /// The last text this note had while it was open.
    pub last_text: Option<String>,
    pub has_file: bool,
    pub revision: u64,
    pub saved: u64,
    pub busy: Option<Busy>,
    pub dirty_since: Option<Instant>,
    pub edited: Instant,
    /// When to try a failed save again, and how often it failed.
    pub retry: Option<(Instant, u32)>,
    pub closing: Option<Closing>,
    pub pinned: bool,
    pub rolled: bool,
    pub rect: Rect,
    /// The window the keyboard came from.
    pub previous: Option<isize>,
}

impl<W> Note<W> {
    pub(super) fn new(id: NoteId, body: String, meta: Meta, now: Instant) -> Self {
        let mut note = Note {
            id,
            window: None,
            size: meta.text_size,
            meta,
            plain: false,
            template: String::new(),
            last_text: None,
            has_file: false,
            revision: 0,
            saved: 0,
            busy: None,
            dirty_since: None,
            edited: now,
            retry: None,
            closing: None,
            pinned: false,
            rolled: false,
            rect: Rect::default(),
            previous: None,
            body,
        };
        note.remember_text();
        note
    }

    pub(super) fn has_text(&self) -> bool {
        !self.body.trim().is_empty() && self.body != self.template
    }

    pub(super) fn remember_text(&mut self) {
        if self.has_text() {
            self.last_text = Some(self.body.clone());
        }
    }

    /// All text was removed; only [`Note::last_text`] still has it.
    pub(super) fn emptied(&self) -> bool {
        !self.has_text() && self.last_text.is_some()
    }

    pub(super) fn dirty(&self) -> bool {
        self.revision != self.saved
    }

    /// A note that never had text gets no file.
    pub(super) fn needs_save(&self) -> bool {
        self.dirty() && (self.has_file || self.has_text())
    }

    pub(super) fn not_saved(&self) -> bool {
        self.retry.is_some()
    }

    pub(super) fn changed(&mut self, now: Instant) {
        self.revision += 1;
        self.edited = now;
        self.dirty_since.get_or_insert(now);
    }

    /// Takes what the window holds, if it differs. The window's editor enforces the size
    /// limit; what it accepted is never refused here.
    pub(super) fn take_text(&mut self, text: String, now: Instant) {
        if text != self.body {
            self.body = text;
            self.changed(now);
            self.remember_text();
        }
    }

    pub(super) fn document(&self) -> Document {
        Document {
            meta: self.meta.clone(),
            body: self.body.clone(),
        }
    }

    /// The note with its last text, if all of it was removed.
    pub(super) fn last_document(&self) -> Document {
        let mut document = self.document();
        if self.emptied()
            && let Some(last) = &self.last_text
        {
            document.body.clone_from(last);
        }
        document
    }

    /// When the next save is due.
    pub(super) fn deadline(&self) -> Option<Instant> {
        if self.busy.is_some() || !self.needs_save() {
            return None;
        }
        if let Some((at, _)) = self.retry {
            return Some(at);
        }
        let idle = self.edited + IDLE;
        Some(
            self.dirty_since
                .map_or(idle, |since| idle.min(since + LONGEST)),
        )
    }

    /// Growing pauses: 1, 2, 4, ... 30 seconds.
    pub(super) fn failed(&mut self, now: Instant) {
        let attempts = self.retry.map_or(0, |(_, attempts)| attempts);
        let pause = Duration::from_secs(1 << attempts.min(5)).min(LONGEST_RETRY);
        self.retry = Some((now + pause, attempts + 1));
    }
}
