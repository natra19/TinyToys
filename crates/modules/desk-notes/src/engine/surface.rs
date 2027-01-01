//! What the engine needs from the outside: windows, the desktop and the worker. The traits for
//! windows mirror the types of the `windows` module, so that tests can use stand-ins.

use std::time::Duration;

use tt_core::Appearance;
use tt_core::convert::LocalTime;
use tt_core::notes::place::{Monitor, Rect};
use tt_core::notes::{NoteColor, TooLarge};

pub(crate) use crate::windows::{ListEvent, NoteEvent, NoteView as View, Row};
use crate::worker::{Job, Out};

/// A note window. Dropping it destroys the window.
pub(crate) trait Surface {
    /// The text the window holds now; an event with it may still be on its way.
    fn text(&self) -> String;
    fn set_text(&self, text: &str);
    fn set_color(&self, color: NoteColor);
    fn set_text_size(&self, size: u8);
    fn set_pinned(&self, pinned: bool);
    fn set_rolled(&self, rolled: bool);
    fn set_not_saved(&self, not_saved: bool);
    fn set_rect(&self, rect: Rect);
    fn set_appearance(&self, appearance: &Appearance);
    fn focus(&self);
    /// Answers [`NoteEvent::PasteWanted`].
    fn insert_text(&self, text: &str) -> Result<(), TooLarge>;
    fn window_id(&self) -> Option<isize>;
}

pub(crate) trait ListSurface {
    fn set_rows(&self, rows: Vec<Row>);
    fn set_trash(&self, rows: Vec<Row>, days: u32);
    fn set_appearance(&self, appearance: &Appearance);
    fn focus(&self);
}

pub(crate) trait Desktop {
    type Note: Surface;
    type List: ListSurface;

    /// Events of this window carry `serial`, and arrive from the event loop.
    fn open_note(&self, serial: u64, view: View) -> Result<Self::Note, String>;
    fn open_list(&self) -> Result<Self::List, String>;
    fn cursor(&self) -> (i32, i32);
    fn monitors(&self) -> Vec<Monitor>;
    fn now(&self) -> LocalTime;
    /// For timing saves.
    fn instant(&self) -> std::time::Instant;
    /// The window in front, if it is not one of ours.
    fn foreground(&self) -> Option<isize>;
    /// Gives the keyboard back to `remembered`, else to the window behind `own`.
    fn return_focus(&self, own: Option<isize>, remembered: Option<isize>);
    fn appearance(&self) -> Appearance;
    fn notice(&self, text: &str);
    /// A notice with an Undo button.
    fn notice_undo(&self, text: &str);
    /// Opens the tool's own page in the TinyToys window.
    fn open_settings(&self);
    fn status_changed(&self);
}

/// The worker, as the engine sees it.
pub(crate) trait Io {
    fn post(&mut self, job: Job);
    /// The next reply, waiting at most `timeout`.
    fn wait(&mut self, timeout: Duration) -> Option<Out>;
}
