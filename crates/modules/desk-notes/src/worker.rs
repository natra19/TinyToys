//! The file work: what the UI thread asks for and what comes back. Jobs run in order on one
//! thread, so the stamps of the files live here.

mod files;
mod thread;

use tt_core::convert::LocalTime;
use tt_core::notes::{Document, NoteId};

use crate::clipboard::{Flavor, Refusal};
use crate::store::{Entry, IoFailure, Layout, Stamp, StoreError};

pub(crate) use files::Files;
pub(crate) use thread::Thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Purpose {
    NewNote,
    /// A paste into the window with this serial number.
    Paste(u64),
}

pub(crate) enum Job {
    /// Start: recover, purge, read the layout and the notes it has open.
    Open {
        days: u32,
        now: LocalTime,
    },
    Save {
        id: NoteId,
        document: Document,
    },
    Check {
        id: NoteId,
    },
    /// The UI took over the content found by a check.
    Adopt {
        id: NoteId,
        stamp: Stamp,
    },
    Load {
        id: NoteId,
    },
    /// Saves `document` if given, then moves the note to Trash.
    Trash {
        id: NoteId,
        document: Option<Document>,
        now: LocalTime,
    },
    /// Removes a note that has no text.
    Discard {
        id: NoteId,
    },
    Restore {
        id: NoteId,
        open: bool,
    },
    DeleteForever {
        id: NoteId,
    },
    List {
        days: u32,
        now: LocalTime,
    },
    SaveLayout(Layout),
    Clipboard(Purpose),
    Copy(String),
    OpenLink(String),
}

/// A note as read, for a window.
pub(crate) struct Note {
    pub id: NoteId,
    pub document: Document,
    /// The file has no front matter: the default text size applies.
    pub plain: bool,
}

pub(crate) enum SaveDone {
    Done,
    /// The text went to a new note. `external`: because the file was changed by someone else.
    Moved {
        id: NoteId,
        external: bool,
    },
}

pub(crate) enum DiskNow {
    Same,
    Changed { note: Note, stamp: Stamp },
    Missing,
    Unreadable,
}

pub(crate) struct Opened {
    pub layout: Layout,
    /// The notes to put back on screen.
    pub notes: Vec<Note>,
    /// Recovery copies became notes.
    pub recovered: bool,
    /// Recovered text the notes folder refused; it has no file yet.
    pub stuck: Vec<Note>,
}

pub(crate) enum Reply {
    Opened(Result<Opened, StoreError>),
    Saved {
        id: NoteId,
        result: Result<SaveDone, IoFailure>,
    },
    Checked {
        id: NoteId,
        disk: DiskNow,
    },
    Loaded(Result<Note, StoreError>),
    Trashed {
        id: NoteId,
        result: Result<NoteId, StoreError>,
        /// The file had been changed by someone else; that version stays a note.
        external: bool,
    },
    Discarded,
    Restored {
        result: Result<Note, StoreError>,
        open: bool,
    },
    /// Trash changed otherwise.
    Deleted,
    Listed {
        notes: Vec<Entry>,
        trash: Vec<Entry>,
    },
    Clipboard {
        purpose: Purpose,
        result: Result<String, Refusal>,
    },
    Copied(Result<(), Refusal>),
    LinkFailed,
    /// A job panicked; `id` is the note it was about.
    Failed {
        id: Option<NoteId>,
    },
}

/// A reply and how many notes there are after the job.
pub(crate) struct Out {
    pub reply: Option<Reply>,
    pub count: usize,
}

impl Job {
    pub(crate) fn note(&self) -> Option<NoteId> {
        match self {
            Job::Save { id, .. }
            | Job::Check { id }
            | Job::Trash { id, .. }
            | Job::Discard { id }
            | Job::Load { id } => Some(*id),
            _ => None,
        }
    }
}

pub(crate) fn flavor(purpose: Purpose) -> Flavor {
    match purpose {
        Purpose::NewNote => Flavor::Markdown,
        Purpose::Paste(_) => Flavor::Plain,
    }
}
