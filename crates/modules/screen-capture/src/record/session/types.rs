//! What goes into a recording and what comes out of it.

use std::time::Duration;

use tt_win::session_watch::SessionEvent;

use super::Face;
use crate::flow::Monitor;
use crate::record::gif::Gif;
use crate::record::tape::{Order, Report};

/// What reaches a recording.
pub(crate) enum Message {
    /// A second of the countdown is over.
    Tick,
    /// Time to look at the running recording again.
    Poll,
    /// The start thread is done.
    Started,
    Report(Report),
    Command(Command),
    /// For the GIF being made.
    Making(crate::record::making::MakingMessage),
    /// A GIF that was given up too late is there all the same.
    LateGif(Box<Saved>, crate::shot::Place),
    /// The countdown could not be shown.
    NoCountdown,
    /// The recording bar could not be shown.
    NoBar,
    Session(SessionEvent),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Command {
    /// Pauses, or resumes.
    Pause,
    /// The bar, the record shortcut and the tray.
    Stop,
    /// Asks first.
    Discard,
    Keep,
    ConfirmDiscard,
}

/// Which shortcuts of a running recording another program holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Taken {
    pub pause: bool,
    pub discard: bool,
}

/// The windows, shortcuts and timers of a recording. Dropping it removes all of them.
pub(crate) trait RecordView {
    /// The countdown with its timer and `Esc`; `None` removes them. `false` when it could
    /// not be shown: nothing of it is left then.
    fn countdown(&mut self, left: Option<u32>, order: &Order, monitors: &[Monitor]) -> bool;
    /// Holds the countdown's `Esc`, or lets it go to whatever has the keyboard.
    fn escape(&mut self, held: bool);
    /// The shortcuts and the refresh timer of a running recording.
    fn running(&mut self, on: bool) -> Taken;
    /// The bar and the frame. `false` when the bar could not be made or shown.
    fn show(&mut self, face: &Face, order: &Order, monitors: &[Monitor]) -> bool;
}

/// The file of a finished recording, for its card.
#[derive(Clone, Debug)]
pub(crate) struct Saved {
    pub path: std::path::PathBuf,
    pub bytes: u64,
    pub duration: Duration,
    pub warnings: Vec<&'static str>,
}

/// How it is over.
#[derive(Debug, Default)]
pub(crate) struct Ending {
    pub notice: Option<String>,
    pub saved: Option<Saved>,
    /// The microphone could not be opened: the setup bar comes back.
    pub microphone: bool,
    /// A GIF that is still to be encoded.
    pub gif: Option<Gif>,
}

/// What a recording leaves when the module goes.
#[derive(Debug, Default)]
pub(crate) struct Quit {
    pub notice: Option<&'static str>,
    pub gif: Option<Gif>,
}

impl Ending {
    pub(super) fn notice(text: &str) -> Self {
        Self {
            notice: Some(text.to_owned()),
            ..Self::default()
        }
    }
}

pub(crate) enum Next {
    Stay,
    Over(Box<Ending>),
}

pub(super) fn over(ending: Ending) -> Next {
    Next::Over(Box::new(ending))
}
