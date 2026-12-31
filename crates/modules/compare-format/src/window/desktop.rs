//! What the window needs from outside: the clipboard, the file dialogs, a worker thread, the
//! keyboard focus and two timers. The real one is in `module::live`; tests use `fake`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tt_win::clipboard::{ClipboardError, Content};
use tt_win::file_dialog::{Request, SaveTarget};

use crate::text::MAX_BYTES;
use crate::ui::CompareWindow;

/// What one read of the clipboard gave. Deliberately without `Debug`: it holds content.
pub(crate) enum Clip {
    Text(String),
    /// Marked private: the text was dropped where it was read.
    Private,
    Empty,
    Failed,
    TooLarge,
}

impl Clip {
    /// The only way content of the clipboard gets into the window.
    pub(crate) fn of(read: Result<Content, ClipboardError>) -> Self {
        match read {
            Ok(content) if content.privacy.is_private() => Self::Private,
            Ok(content) => match content.text {
                Some(text) if text.len() > MAX_BYTES => Self::TooLarge,
                Some(text) if !text.is_empty() => Self::Text(text),
                _ => Self::Empty,
            },
            Err(ClipboardError::TooLarge) => Self::TooLarge,
            Err(error) => {
                tracing::warn!(%error, "the clipboard was not read");
                Self::Failed
            }
        }
    }
}

/// Where a chosen save goes: only the save dialog makes the real one.
pub(crate) trait SaveTo: Send {
    /// Atomic; blocks.
    fn write(&self, bytes: &[u8]) -> io::Result<()>;
}

impl SaveTo for SaveTarget {
    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        SaveTarget::write(self, bytes)
    }
}

/// What comes back from other threads. `token` is the one the request was made with.
pub(crate) enum Reply {
    /// The worker finished something.
    JobsDone,
    Clipboard {
        token: u64,
        clip: Clip,
    },
    /// The answer of [`Desktop::copy`].
    Copied(bool),
    /// The open dialog closed; `None` when cancelled.
    Chosen {
        token: u64,
        path: Option<PathBuf>,
    },
    /// The save dialog closed.
    Target {
        token: u64,
        target: Option<Box<dyn SaveTo>>,
    },
    DialogFailed {
        token: u64,
        saving: bool,
    },
    /// A file was written, or not.
    Saved(bool),
}

pub(crate) type Reporter = Arc<dyn Fn(Reply) + Send + Sync>;
pub(crate) type Job = Box<dyn FnOnce() + Send>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TimerKind {
    /// Validation after typing stops.
    Validate,
    /// When `Working…` appears.
    Working,
}

pub(crate) trait Desktop {
    /// Runs `job` on the one worker thread, after those before it.
    fn run(&self, job: Job);
    /// How other threads answer.
    fn reporter(&self) -> Reporter;
    /// Reads the clipboard once, off the UI thread.
    fn read_clipboard(&self, token: u64);
    /// Writes `text` as a normal clipboard entry, off the UI thread.
    fn copy(&self, text: String);
    fn open_file(&self, token: u64, request: Request, owner: &slint::Window);
    fn save_file(&self, token: u64, request: Request, owner: &slint::Window);
    fn close_dialogs(&self);
    /// Notes which window has the keyboard, before this one opens.
    fn remember_focus(&self);
    fn return_focus(&self);
    fn has_keyboard(&self, window: &slint::Window) -> bool;
    fn activate(&self, window: &slint::Window);
    /// Sizes and places the shown window inside the work area, themes its title bar and gives
    /// it the keyboard. `size` is logical.
    fn present(&self, ui: &CompareWindow, size: (u16, u16), dark: bool);
    /// The logical size [`Desktop::present`] gave the window: smaller than asked on a small
    /// screen.
    fn placed(&self) -> Option<(u16, u16)>;
    /// Runs a job that writes a file: it is finished even when the app is quitting.
    fn save(&self, job: Job);
    fn retheme(&self, ui: &CompareWindow, dark: bool);
    /// Replaces the timer of this kind.
    fn arm(&self, timer: TimerKind, after: Duration, fire: Box<dyn FnOnce()>);
    fn disarm(&self, timer: TimerKind);
}
