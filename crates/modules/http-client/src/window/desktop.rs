//! What the window needs from outside: threads, the clipboard, the save dialog, the network,
//! the keyboard focus and timers. The real one is in `module::live`; tests use `fake`.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tt_http::store::RecycleBin;
use tt_win::clipboard::{ClipboardError, Content};
use tt_win::file_dialog::{Request, SaveTarget};

use super::Inner;
use crate::jobs::lane::Job;
use crate::jobs::transport::Transport;
use crate::ui::HttpWindow;

/// The most of a paste that is taken.
const MAX_PASTE: usize = 4 * 1024 * 1024;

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
                Some(text) if text.len() > MAX_PASTE => Self::TooLarge,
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
    fn path(&self) -> &std::path::Path;

    /// Atomic; blocks.
    fn write(&self, bytes: &[u8]) -> io::Result<()>;
}

impl SaveTo for SaveTarget {
    fn path(&self) -> &std::path::Path {
        SaveTarget::path(self)
    }

    fn write(&self, bytes: &[u8]) -> io::Result<()> {
        SaveTarget::write(self, bytes)
    }
}

/// What comes back from other threads.
pub(crate) enum Reply {
    /// Work finished or moved on: applied to the window, dropped if it is gone.
    Window(Box<dyn FnOnce(&Inner) + Send>),
    Clipboard {
        token: u64,
        clip: Clip,
    },
    /// The answer of [`Desktop::copy`].
    Copied(bool),
    /// The save dialog closed.
    Target {
        token: u64,
        target: Option<Box<dyn SaveTo>>,
    },
    DialogFailed,
    /// A `Forget …` of the settings page could not be written.
    ForgetFailed,
    /// The open or folder dialog closed.
    Picked {
        token: u64,
        path: Option<PathBuf>,
    },
}

/// The read of the certificate store.
pub(crate) type Certificates =
    Box<dyn FnOnce() -> io::Result<Vec<tt_win::cert_store::ClientCertificate>> + Send>;

pub(crate) type Reporter = Arc<dyn Fn(Reply) + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum TimerKind {
    /// Checking the body after typing stops.
    Validate,
    /// The elapsed time of a running request; armed only while one runs.
    Elapsed,
    /// The caret resting in a variable.
    Card,
    /// Writing the edited environment after typing stops.
    Environment,
}

pub(crate) trait Desktop {
    /// Runs `job` on the worker thread for views and checks.
    fn run(&self, job: Job);
    /// Runs `job` on the thread of the Export preview, which may take long.
    fn aside(&self, job: Job);
    /// Runs `job` on the thread that reads and writes local data; finished also when the app
    /// is quitting.
    fn disk(&self, job: Job);
    /// Runs one request on a thread of its own.
    fn request(&self, job: Job);
    /// Waits a short while for the requests, which were told to cancel.
    fn join_requests(&self);
    fn transport(&self) -> Arc<dyn Transport>;
    /// How other threads answer.
    fn reporter(&self) -> Reporter;
    /// Reads the clipboard once, off the UI thread.
    fn read_clipboard(&self, token: u64);
    /// Writes `text`, with the exclusion formats if `private`, off the UI thread.
    fn copy(&self, text: String, private: bool);
    fn save_file(&self, token: u64, request: Request, owner: &slint::Window);
    /// Answers with [`Reply::Picked`].
    fn choose_file(&self, token: u64, request: Request, owner: &slint::Window);
    /// Answers with [`Reply::Picked`].
    fn choose_folder(&self, token: u64, owner: &slint::Window);
    /// The user's Documents, for the folder of new collections.
    fn documents(&self) -> Option<PathBuf>;
    fn bin(&self) -> Arc<dyn RecycleBin + Send + Sync>;
    /// Opens a sign-in page in the browser. Only a click on `Get token` leads here.
    fn open_url(&self, url: String);
    /// Reads the certificate store; blocks, so it runs off the UI thread.
    fn certificates(&self) -> Certificates;
    /// Shows a file in Explorer.
    fn reveal(&self, path: PathBuf);
    fn close_dialogs(&self);
    /// Notes which window has the keyboard, before this one opens.
    fn remember_focus(&self);
    fn return_focus(&self);
    fn has_keyboard(&self, window: &slint::Window) -> bool;
    fn activate(&self, window: &slint::Window);
    /// Sizes and places the shown window inside the work area, themes its title bar and gives
    /// it the keyboard. `size` is logical.
    fn present(&self, ui: &HttpWindow, size: (u16, u16), dark: bool);
    /// The logical size [`Desktop::present`] gave the window.
    fn placed(&self) -> Option<(u16, u16)>;
    fn retheme(&self, ui: &HttpWindow, dark: bool);
    /// Replaces the timer of this kind.
    fn arm(&self, timer: TimerKind, after: Duration, fire: Box<dyn FnOnce()>);
    fn disarm(&self, timer: TimerKind);
}
