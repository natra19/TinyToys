//! Pinning other programs' windows on top, with a border around each.
//!
//! One thread with a message loop owns the pinned list, the WinEvent hooks and the
//! border windows. Callers only send it commands, so a hung target never blocks them.

mod border;
mod candidate;
mod geometry;
mod hooks;
#[cfg(feature = "test-support")]
pub mod probe;
mod target;
mod worker;

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

pub(crate) use candidate::SHELL_CLASSES;
pub use candidate::{Candidate, candidate};

/// Longest a caller waits for the thread to start or stop.
const THREAD_TIMEOUT: Duration = Duration::from_secs(3);
/// Wakes the pins thread to look at its queues.
const WM_WAKE: u32 = WM_APP;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorderStyle {
    pub show: bool,
    pub color: (u8, u8, u8),
    /// Logical pixels, 1 to 8.
    pub thickness: u8,
}

/// Why a window stopped being pinned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnpinReason {
    Asked,
    /// Closed or hidden.
    Gone,
    /// Another program took it out of the topmost band.
    LostTopmost,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinEvent {
    Pinned {
        window: isize,
        border: bool,
        /// As read once title changes were being watched.
        title: String,
    },
    PinFailed {
        window: isize,
    },
    Unpinned {
        window: isize,
        reason: UnpinReason,
    },
    TitleChanged {
        window: isize,
        title: String,
    },
    /// Only sent when at least one window was found.
    LeftoversUnpinned {
        count: usize,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum PinError {
    #[error("the pinning thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the border window class could not be registered: {0}")]
    Class(windows::core::Error),
    #[error("the pinning thread did not answer")]
    NoAnswer,
}

enum Command {
    Pin(isize),
    Unpin(isize),
    SetStyle(BorderStyle),
    UnpinLeftovers,
    Stop,
}

/// Whether the window covers its whole monitor. `None` if its frame cannot be read.
pub(crate) fn fills_monitor(window: isize) -> Option<bool> {
    target::shape(window).map(|(shape, _)| shape.fills_monitor())
}

/// Handle to the pins thread. Dropping it unpins everything.
pub struct Pins {
    commands: mpsc::Sender<Command>,
    thread_id: u32,
    done: mpsc::Receiver<()>,
    stopped: bool,
}

impl Pins {
    /// `notify` runs on the pins thread and must return quickly.
    pub fn start(
        style: BorderStyle,
        notify: impl Fn(PinEvent) + Send + 'static,
    ) -> Result<Self, PinError> {
        let (commands, inbox) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tt-pins".into())
            .spawn(move || {
                worker::run(style, Box::new(notify), &inbox, &ready);
                // The receiver is gone when nobody waits for the end.
                let _ = finished.send(());
            })?;
        let thread_id = started
            .recv_timeout(THREAD_TIMEOUT)
            .map_err(|_| PinError::NoAnswer)?
            .map_err(PinError::Class)?;
        Ok(Self {
            commands,
            thread_id,
            done,
            stopped: false,
        })
    }

    /// Answered by `Pinned` or `PinFailed`; nothing for a window already pinned.
    pub fn pin(&self, window: isize) {
        self.send(Command::Pin(window));
    }

    /// Nothing happens for a window that is not pinned.
    pub fn unpin(&self, window: isize) {
        self.send(Command::Unpin(window));
    }

    pub fn set_style(&self, style: BorderStyle) {
        self.send(Command::SetStyle(style));
    }

    /// Unpins every window carrying our property that this object did not pin.
    pub fn unpin_leftovers(&self) {
        self.send(Command::UnpinLeftovers);
    }

    /// Unpins all and removes borders and hooks. Waits for at most a few seconds.
    pub fn stop(mut self) {
        self.shut_down();
    }

    fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::warn!("the pins thread has ended");
            return;
        }
        // SAFETY: a message without pointers. It fails only if the thread has ended.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0)) };
    }

    fn shut_down(&mut self) {
        if std::mem::replace(&mut self.stopped, true) {
            return;
        }
        self.send(Command::Stop);
        if self.done.recv_timeout(THREAD_TIMEOUT).is_err() {
            tracing::warn!("the pins thread did not stop in time");
        }
    }
}

impl Drop for Pins {
    fn drop(&mut self) {
        self.shut_down();
    }
}
