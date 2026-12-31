//! Scrolling capture: the frame source, position sources and wheel input, run on a thread of
//! their own. The course of the capture is [`tt_core::capture::scroll`].
//!
//! The caller hides its overlay before [`ScrollCapture::start`] and keeps its own windows out
//! of pictures (`WDA_EXCLUDEFROMCAPTURE`). Input is only ever sent to the window that was at
//! the region when the capture started. Nothing about its content is logged.

mod desk;
mod frames;
mod position;
mod target;
#[cfg(test)]
mod tests;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use tt_core::capture::scroll::{self as course, Command};
pub use tt_core::capture::scroll::{End, Event, Outcome, ScrollStop};
use tt_core::capture::stitch::MIN_HEIGHT;
use tt_core::capture::{Point, Rect};

use crate::focus::Target;
use crate::grab::DpiAware;
use crate::session_watch::SessionWatch;
use crate::window_at::{self, Picked};

/// What to capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    /// The part that scrolls, in physical pixels of the virtual desktop.
    pub region: Rect,
    /// The top-level window it belongs to; `None` takes the one at the middle of the region.
    pub window: Option<isize>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the region is under {MIN_HEIGHT} px high")]
    TooShort,
    #[error("no window of another program is there")]
    NoTarget,
    #[error("the capture thread could not be started: {0}")]
    Thread(#[from] std::io::Error),
}

/// Told on the capture's thread, which must not be held up.
#[derive(Debug)]
pub enum Report {
    Event(Event),
    /// The last report of a capture.
    Ended(Outcome),
}

/// Set while nothing may be sent. It is held while input goes out, so nothing is sent after a
/// call that sets it has returned.
type Halted = Arc<Mutex<bool>>;

/// A running capture. Dropping it cancels and waits for its threads.
pub struct ScrollCapture {
    commands: Sender<Command>,
    halted: Halted,
    /// Ends the capture on lock and sleep.
    _session: Option<SessionWatch>,
    thread: Option<JoinHandle<()>>,
}

impl ScrollCapture {
    /// Starts capturing what the person scrolls.
    pub fn start(
        request: Request,
        mut on_report: impl FnMut(Report) + Send + 'static,
    ) -> Result<Self, StartError> {
        if request.region.height < MIN_HEIGHT || request.region.width == 0 {
            return Err(StartError::TooShort);
        }
        let _dpi = DpiAware::enter();
        let target = target_of(request).ok_or(StartError::NoTarget)?;
        let (commands, received) = mpsc::channel();
        let halted = Halted::default();
        let gate = Arc::clone(&halted);
        let thread = thread::Builder::new()
            .name("tt-scroll-capture".into())
            .spawn(move || {
                let _dpi = DpiAware::enter();
                let outcome = catch_unwind(AssertUnwindSafe(|| {
                    let (mut desk, margin) =
                        desk::WinDesk::new(request.region, target, received, gate);
                    course::run(&mut desk, margin, &mut |event| {
                        on_report(Report::Event(event));
                    })
                    .ok()
                }));
                let outcome = outcome.ok().flatten().unwrap_or_else(|| {
                    tracing::error!("scrolling capture failed");
                    Outcome {
                        end: End::Failed,
                        stitched: None,
                    }
                });
                on_report(Report::Ended(outcome));
            })?;
        let session = watch_session(commands.clone(), Arc::clone(&halted));
        Ok(Self {
            commands,
            halted,
            _session: session,
            thread: Some(thread),
        })
    }

    pub fn done(&self) {
        self.send(Command::Done, true);
    }

    pub fn cancel(&self) {
        self.send(Command::Cancel, true);
    }

    /// Starts automatic scrolling.
    pub fn scroll(&self) {
        self.send(Command::Scroll, false);
    }

    pub fn stop_scrolling(&self) {
        self.send(Command::StopScrolling, true);
    }

    fn send(&self, command: Command, halt: bool) {
        send(&self.commands, &self.halted, command, halt);
    }
}

fn send(commands: &Sender<Command>, halted: &Halted, command: Command, halt: bool) {
    *halted.lock().unwrap_or_else(PoisonError::into_inner) = halt;
    // Fails only when the capture has already ended.
    let _ = commands.send(command);
}

/// Without the watch the capture still runs: a locked screen cannot be read, which ends it.
fn watch_session(commands: Sender<Command>, halted: Halted) -> Option<SessionWatch> {
    SessionWatch::start(move |_| send(&commands, &halted, Command::Lock, true))
        .inspect_err(|error| tracing::warn!(%error, "lock and sleep are not watched"))
        .ok()
}

impl Drop for ScrollCapture {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take()
            // Dropped from a report: the thread ends by itself.
            && thread.thread().id() != thread::current().id()
        {
            // A panic was already caught on the thread.
            let _ = thread.join();
        }
    }
}

fn target_of(request: Request) -> Option<Target> {
    let window = match request.window {
        Some(window) => window,
        None => {
            let Point { x, y } = middle(request.region);
            match window_at::window_at(x, y) {
                Picked::Window { window, .. } => window,
                Picked::Ghost | Picked::Nothing => return None,
            }
        }
    };
    Target::from_window(window).filter(|t| t.pid() != std::process::id())
}

fn middle(region: Rect) -> Point {
    Point {
        x: region.origin.x.saturating_add_unsigned(region.width / 2),
        y: region.origin.y.saturating_add_unsigned(region.height / 2),
    }
}
