//! Picking a colour from a frozen picture of the screen.
//!
//! One thread with a message loop captures every monitor, shows each picture in a
//! borderless topmost window on its monitor, takes the mouse and keyboard there and
//! releases everything again. There is no hook. All coordinates are physical pixels.
//! The pictures stay in memory and their content is never logged.

mod input;
mod loupe;
pub(crate) mod overlay;
#[cfg(feature = "test-support")]
pub mod probe;
pub(crate) mod sample;
pub(crate) mod worker;

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tt_core::Rgb;
use tt_core::color::loupe::Pixels;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

use crate::window_style::{Monitor, Point};

pub use loupe::{place_loupe, style_loupe};

/// Longest a caller waits for the thread to start or stop.
const THREAD_TIMEOUT: Duration = Duration::from_secs(3);
/// Wakes the picking thread.
const WM_WAKE: u32 = WM_APP;

/// What the picking thread reports. `Picked`, `Cancelled` and `Failed` come exactly
/// once, last, and only after every window and picture is gone and the focus was
/// handed back.
#[derive(Clone, Copy)]
// Events are handed over one at a time; boxing the pixels would only add an allocation.
#[allow(clippy::large_enum_variant)]
pub enum PickEvent {
    /// The pictures are on screen and have the keyboard. `overlay` is the window
    /// under the cursor.
    Ready {
        overlay: isize,
    },
    /// The cursor is on another pixel. The first comes right after `Ready`. A
    /// receiver that is slower than the mouse keeps only the latest.
    Moved {
        at: Point,
        monitor: Monitor,
        pixels: Pixels,
    },
    /// Wheel or `+`/`-` steps; positive is closer.
    Zoom(i32),
    Picked {
        at: Point,
        color: Rgb,
    },
    Cancelled(Cancel),
    Failed(Fail),
}

/// The picked colour must not reach a log, not even through `{:?}`.
impl fmt::Debug for PickEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready { .. } => formatter.write_str("Ready"),
            Self::Moved { .. } => formatter.write_str("Moved"),
            Self::Zoom(steps) => write!(formatter, "Zoom({steps})"),
            Self::Picked { .. } => formatter.write_str("Picked"),
            Self::Cancelled(cancel) => write!(formatter, "Cancelled({cancel:?})"),
            Self::Failed(fail) => write!(formatter, "Failed({fail:?})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cancel {
    /// Esc, right click, a close request or [`Pick::cancel`].
    Asked,
    /// Another window took the keyboard; the focus is left where it is.
    FocusLost,
    DisplayChanged,
    /// The session was locked.
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fail {
    /// The screen could not be read (locked, secure desktop).
    Capture,
    /// The overlay could not be shown or focused, or the thread hit a fault.
    Overlay,
}

#[derive(Debug, thiserror::Error)]
pub enum PickError {
    #[error("the picking thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the picking thread did not answer")]
    NoAnswer,
}

/// What the handle asks of the thread.
#[derive(Default)]
struct Requests {
    cancel: AtomicBool,
    /// The handle is being dropped: its thread may be blocked waiting for this one.
    dropped: AtomicBool,
    finished: AtomicBool,
}

/// Handle to one picking. Dropping it cancels and releases everything.
pub struct Pick {
    requests: Arc<Requests>,
    thread_id: u32,
    done: mpsc::Receiver<()>,
}

impl Pick {
    /// Starts picking. `notify` runs on the picking thread and must return quickly.
    pub fn start(notify: impl Fn(PickEvent) + Send + 'static) -> Result<Self, PickError> {
        let requests = Arc::new(Requests::default());
        let shared = Arc::clone(&requests);
        let (ready, started) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tt-screen-pick".into())
            .spawn(move || {
                worker::run(&notify, &shared, &ready);
                // The receiver is gone when nobody waits for the end.
                let _ = finished.send(());
            })?;
        let thread_id = started
            .recv_timeout(THREAD_TIMEOUT)
            .map_err(|_| PickError::NoAnswer)?;
        Ok(Self {
            requests,
            thread_id,
            done,
        })
    }

    /// Asks the thread to stop; it answers with `Cancelled(Asked)`, unless it has
    /// already ended for another reason.
    pub fn cancel(&self) {
        self.requests.cancel.store(true, SeqCst);
        if !self.requests.finished.load(SeqCst) {
            // SAFETY: a message without pointers. It fails only if the thread has ended.
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for Pick {
    fn drop(&mut self) {
        if self.requests.finished.load(SeqCst) {
            return;
        }
        self.requests.dropped.store(true, SeqCst);
        self.cancel();
        // SAFETY: no preconditions.
        let own = unsafe { GetCurrentThreadId() } == self.thread_id;
        // Dropped from inside `notify`, the thread cannot wait for itself.
        if !own && self.done.recv_timeout(THREAD_TIMEOUT).is_err() {
            tracing::warn!("the picking thread did not stop in time");
        }
    }
}

#[cfg(test)]
mod tests;
