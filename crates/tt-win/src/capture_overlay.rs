//! The frozen overlay of Screen Capture: one borderless topmost window per monitor showing
//! its picture 1:1, with the dim, the window outline, the selection and the magnifier.
//!
//! It holds no capture logic. It draws the [`View`] it is given and reports pointer and key
//! events in physical pixels of the virtual desktop; the caller decides what they mean. A
//! thread of its own owns the windows and bitmaps and removes them on [`CaptureOverlay::close`],
//! drop, `Esc`, focus loss, display change, session lock, error or panic. There is no hook
//! into input. Pictures and labels are never logged.

mod announce;
mod input;
mod paint;
mod scene;
mod stage;
#[cfg(test)]
mod tests;
mod theme;
mod window;
mod worker;

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tt_core::capture::{Picture, Point, Rect};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_APP};

/// Longest a caller waits for the thread to start or stop.
const THREAD_TIMEOUT: Duration = Duration::from_secs(3);
/// Wakes the overlay thread.
const WM_WAKE: u32 = WM_APP;

/// The frozen picture of one monitor.
#[derive(Debug)]
pub struct ScreenImage {
    /// The top left corner of the monitor on the virtual desktop.
    pub origin: Point,
    pub dpi: u32,
    /// Exactly the size of the monitor.
    pub picture: Picture,
}

/// The theme of the labels. High contrast is found by the overlay itself and wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

/// What to draw and how to treat `Esc`. The default is a dimmed screen with a cross.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct View {
    /// The window under the pointer.
    pub outline: Option<Outline>,
    /// Extra outlines kept visible at the same time (for ticked monitors in Screen mode).
    pub outlines: Vec<Outline>,
    pub selection: Option<Selection>,
    /// Monitor rectangles inside `selection` that stay dimmed because they were not ticked.
    pub masked: Vec<Rect>,
    /// The pixel the magnifier shows; `None` hides it.
    pub magnifier: Option<Point>,
    pub cursor: Cursor,
    pub escape: Escape,
}

/// The label holds a window title: it must not reach a log, so there is no `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub struct Outline {
    pub rect: Rect,
    /// The chip inside the top left corner; empty for none.
    pub label: String,
}

/// The selected area. Its size label and the announced text are made from `rect`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Selection {
    pub rect: Rect,
    pub handles: Handles,
}

/// Which resize handles are drawn, at `Rect::handle_point`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Handles {
    #[default]
    Hidden,
    Corners,
    All,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Cursor {
    #[default]
    Cross,
    Arrow,
    Move,
    /// The four resize cursors, named after the directions they point.
    SizeNorthSouth,
    SizeWestEast,
    SizeNorthWestSouthEast,
    SizeNorthEastSouthWest,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Escape {
    /// The overlay closes by itself.
    #[default]
    Closes,
    /// There is a step to go back: `Esc` is only reported. Answer it with any command,
    /// usually [`CaptureOverlay::set_view`], or drop the overlay. Without an answer the
    /// overlay closes after two seconds, or on the next `Esc`.
    Reported,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

/// What the overlay reports. Positions are physical pixels of the virtual desktop and may
/// be negative or outside every monitor while a button is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayEvent {
    /// The pictures are up and have the keyboard. `window` is the overlay that has it.
    Ready {
        window: isize,
    },
    Moved {
        at: Point,
        modifiers: Modifiers,
    },
    /// `clicks` is 2 for the second press of a double click.
    Pressed {
        button: Button,
        at: Point,
        clicks: u8,
        modifiers: Modifiers,
    },
    Released {
        button: Button,
        at: Point,
        modifiers: Modifiers,
    },
    /// The system took the mouse away while a button was down: drop the drag.
    DragLost,
    /// Positive is away from the user; 120 is one notch.
    Wheel {
        at: Point,
        delta: i32,
        modifiers: Modifiers,
    },
    /// A virtual key code. Keys already down when the overlay appeared are never reported.
    KeyDown {
        key: u16,
        repeat: bool,
        modifiers: Modifiers,
    },
    /// Act on this one for keys that close, so that no release reaches the window behind.
    KeyUp {
        key: u16,
        modifiers: Modifiers,
    },
    /// Always last and exactly once, after every window and picture is gone.
    Closed(CloseReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseReason {
    /// [`CaptureOverlay::close`] or drop.
    Asked,
    /// `Esc`, `Alt+F4` or a close request.
    Escape,
    /// Another window took the keyboard; the focus is left where it is.
    FocusLost,
    DisplayChanged,
    /// The session was locked.
    Locked,
    /// A menu still covers the overlay or Windows denied keyboard focus.
    Blocked,
    /// The overlay could not be shown or its thread hit a fault.
    Failed,
}

#[derive(Debug, thiserror::Error)]
pub enum OverlayError {
    #[error("the overlay thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the overlay thread did not answer")]
    NoAnswer,
}

enum Command {
    View(Box<View>),
    Patch(Point, Picture),
    Companions(Vec<isize>),
    Close,
}

/// Only tests run without showing anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Shown,
    #[cfg(test)]
    Hidden,
}

#[derive(Default)]
struct Flags {
    /// The handle is being dropped: its thread may be blocked waiting for this one.
    dropped: AtomicBool,
    finished: AtomicBool,
}

/// Handle to the overlay. Dropping it closes the overlay and releases everything.
pub struct CaptureOverlay {
    commands: mpsc::Sender<Command>,
    flags: std::sync::Arc<Flags>,
    thread_id: u32,
    done: mpsc::Receiver<()>,
}

impl fmt::Debug for CaptureOverlay {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CaptureOverlay")
    }
}

impl CaptureOverlay {
    /// Shows one window per picture and takes the keyboard. Take the pictures first.
    ///
    /// `notify` runs on the overlay thread: it must return at once and never wait for the
    /// thread that owns this handle. A failure arrives as `Closed(Failed)`.
    pub fn show(
        screens: Vec<ScreenImage>,
        appearance: Appearance,
        notify: impl Fn(OverlayEvent) + Send + 'static,
    ) -> Result<Self, OverlayError> {
        Self::start(screens, appearance, Mode::Shown, notify)
    }

    fn start(
        screens: Vec<ScreenImage>,
        appearance: Appearance,
        mode: Mode,
        notify: impl Fn(OverlayEvent) + Send + 'static,
    ) -> Result<Self, OverlayError> {
        let flags = std::sync::Arc::new(Flags::default());
        let shared = std::sync::Arc::clone(&flags);
        let (commands, received) = mpsc::channel();
        let (ready, started) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tt-capture-overlay".into())
            .spawn(move || {
                let request = worker::Request {
                    screens,
                    appearance,
                    mode,
                };
                worker::run(request, &received, &shared, &ready, &notify);
                // The receiver is gone when nobody waits for the end.
                let _ = finished.send(());
            })?;
        let thread_id = started
            .recv_timeout(THREAD_TIMEOUT)
            .map_err(|_| OverlayError::NoAnswer)?;
        Ok(Self {
            commands,
            flags,
            thread_id,
            done,
        })
    }

    /// Draws this from now on. Only what changed is painted again.
    pub fn set_view(&self, view: View) {
        self.send(Command::View(Box::new(view)));
    }

    /// Replaces the part of the frozen picture that starts at `at`, for drawings.
    pub fn patch(&self, at: Point, picture: Picture) {
        self.send(Command::Patch(at, picture));
    }

    /// The caller's own windows above the overlay (strip, toolbar, panels), replacing the
    /// previous list. They may take the keyboard and stay above the overlay. Call right
    /// after showing one. Do not make the overlay their owner, and drop the overlay before
    /// hiding them, so that the focus can go back.
    pub fn set_companions(&self, windows: Vec<isize>) {
        self.send(Command::Companions(windows));
    }

    /// Removes the overlay; `Closed(Asked)` follows, unless it has already closed.
    pub fn close(&self) {
        self.send(Command::Close);
    }

    fn send(&self, command: Command) {
        // Both fail only when the thread has ended, which `Closed` has told.
        if self.commands.send(command).is_ok() && !self.flags.finished.load(SeqCst) {
            // SAFETY: a message without pointers.
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for CaptureOverlay {
    fn drop(&mut self) {
        if self.flags.finished.load(SeqCst) {
            return;
        }
        self.flags.dropped.store(true, SeqCst);
        self.close();
        // SAFETY: no preconditions.
        let own = unsafe { GetCurrentThreadId() } == self.thread_id;
        // Dropped from inside `notify`, the thread cannot wait for itself.
        if !own && self.done.recv_timeout(THREAD_TIMEOUT).is_err() {
            tracing::warn!("the overlay thread did not stop in time");
        }
    }
}
