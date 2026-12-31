//! What raw window input means: the events to report, when to close. No Win32 calls.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use tt_core::capture::Point;

use super::{Button, CloseReason, Escape, Modifiers, OverlayEvent};

const VK_ESCAPE: u16 = 0x1B;
const VK_F4: u16 = 0x73;
/// How long a reported `Esc` may stay without an answer before the overlay closes.
pub(super) const ESCAPE_TIMEOUT: Duration = Duration::from_secs(2);
/// A second `Esc` closes only after this, so that a quick double press loses no drawing.
pub(super) const ESCAPE_GRACE: Duration = Duration::from_millis(300);
/// How long a window of this process may take to be named a companion.
pub(super) const FOCUS_GRACE: Duration = Duration::from_millis(500);

/// One thing that happened to an overlay window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Raw {
    Moved(Point),
    Down(Button, Point, u8),
    Up(Button, Point),
    CaptureLost,
    Wheel(Point, i32),
    KeyDown {
        key: u16,
        repeat: bool,
    },
    KeyUp(u16),
    /// Another window may have taken the keyboard from one of ours.
    FocusMoved,
    Close,
    DisplayChanged,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    Report(OverlayEvent),
    Close(CloseReason),
    /// Look at who has the keyboard.
    CheckFocus,
}

/// Who has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Front {
    /// An overlay or a companion.
    Ours,
    /// Another window of this process: perhaps a companion not named yet.
    SameProcess,
    /// No window, as in the middle of a switch.
    Nobody,
    OtherProcess,
}

#[derive(Default)]
pub(super) struct Input {
    /// Keys whose first press was seen here.
    keys: HashSet<u16>,
    buttons: HashSet<u8>,
    escape_asked: Option<Instant>,
    focus_doubted: Option<Instant>,
}

impl Input {
    pub(super) fn on(
        &mut self,
        raw: Raw,
        modifiers: Modifiers,
        escape: Escape,
        now: Instant,
    ) -> Option<Step> {
        use OverlayEvent as E;
        let report = |event| Some(Step::Report(event));
        match raw {
            Raw::Moved(at) => report(E::Moved { at, modifiers }),
            Raw::Down(button, at, clicks) => {
                self.buttons.insert(button as u8);
                report(E::Pressed {
                    button,
                    at,
                    clicks,
                    modifiers,
                })
            }
            // A release counts only if its press was seen on an overlay.
            Raw::Up(button, at) => {
                self.buttons
                    .remove(&(button as u8))
                    .then_some(Step::Report(E::Released {
                        button,
                        at,
                        modifiers,
                    }))
            }
            Raw::CaptureLost => {
                let dragging = !self.buttons.is_empty();
                self.buttons.clear();
                dragging.then_some(Step::Report(E::DragLost))
            }
            Raw::Wheel(at, delta) => report(E::Wheel {
                at,
                delta,
                modifiers,
            }),
            Raw::KeyDown { key, repeat } => {
                // Held from before the overlay: it only ever arrives as a repeat.
                if repeat && !self.keys.contains(&key) {
                    return None;
                }
                self.keys.insert(key);
                report(E::KeyDown {
                    key,
                    repeat,
                    modifiers,
                })
            }
            Raw::KeyUp(key) => {
                if !self.keys.remove(&key) {
                    return None;
                }
                self.released(key, modifiers, escape, now)
            }
            Raw::FocusMoved => Some(Step::CheckFocus),
            Raw::Close => Some(Step::Close(CloseReason::Escape)),
            Raw::DisplayChanged => Some(Step::Close(CloseReason::DisplayChanged)),
            Raw::Locked => Some(Step::Close(CloseReason::Locked)),
        }
    }

    fn released(
        &mut self,
        key: u16,
        modifiers: Modifiers,
        escape: Escape,
        now: Instant,
    ) -> Option<Step> {
        let report = Some(Step::Report(OverlayEvent::KeyUp { key, modifiers }));
        if key == VK_F4 && modifiers.alt {
            return Some(Step::Close(CloseReason::Escape));
        }
        if key != VK_ESCAPE {
            return report;
        }
        // Shift+Esc always closes.
        if escape == Escape::Closes || modifiers.shift {
            return Some(Step::Close(CloseReason::Escape));
        }
        match self.escape_asked {
            Some(asked) if now.duration_since(asked) >= ESCAPE_GRACE => {
                Some(Step::Close(CloseReason::Escape))
            }
            Some(_) => report,
            None => {
                self.escape_asked = Some(now);
                report
            }
        }
    }

    /// A button that went down on an overlay is still down.
    pub(super) fn dragging(&self) -> bool {
        !self.buttons.is_empty()
    }

    /// The caller sent a command: it is alive.
    pub(super) fn answered(&mut self) {
        self.escape_asked = None;
    }

    /// Decides what a change of the foreground window means. `deadline_passed` when the
    /// grace of an earlier doubt is over.
    pub(super) fn focus(&mut self, front: Front, now: Instant) -> Option<Step> {
        let lost = Some(Step::Close(CloseReason::FocusLost));
        match front {
            Front::Ours => {
                self.focus_doubted = None;
                None
            }
            Front::OtherProcess => lost,
            Front::SameProcess | Front::Nobody => match self.focus_doubted {
                Some(since) if now.duration_since(since) >= FOCUS_GRACE => lost,
                Some(_) => None,
                None => {
                    self.focus_doubted = Some(now);
                    None
                }
            },
        }
    }

    /// When the thread has to look again without a message; `None` waits for one.
    pub(super) fn deadline(&self) -> Option<Instant> {
        let escape = self.escape_asked.map(|at| at + ESCAPE_TIMEOUT);
        let focus = self.focus_doubted.map(|at| at + FOCUS_GRACE);
        escape.into_iter().chain(focus).min()
    }

    /// What a passed deadline does.
    pub(super) fn expired(&mut self, now: Instant) -> Option<Step> {
        if self
            .escape_asked
            .is_some_and(|at| now.duration_since(at) >= ESCAPE_TIMEOUT)
        {
            return Some(Step::Close(CloseReason::Escape));
        }
        self.focus_doubted
            .is_some_and(|at| now.duration_since(at) >= FOCUS_GRACE)
            .then_some(Step::CheckFocus)
    }
}
