//! The frozen overlay as the flow uses it: the handle, and what its events mean.

#[cfg(test)]
mod tests;

use tt_core::capture::{Picture, Point};
use tt_win::capture_overlay::{Button, CaptureOverlay, CloseReason, OverlayEvent, View};

use crate::flow::{Input, Key};

/// The overlay of one capture. Dropping it takes every frozen screen away.
pub(crate) trait Overlay {
    fn set_view(&self, view: View);
    fn patch(&self, at: Point, picture: Picture);
    /// Our own windows, which may take the keyboard and stay above the overlay.
    fn set_companions(&self, windows: Vec<isize>);
}

impl Overlay for CaptureOverlay {
    fn set_view(&self, view: View) {
        CaptureOverlay::set_view(self, view);
    }

    fn patch(&self, at: Point, picture: Picture) {
        CaptureOverlay::patch(self, at, picture);
    }

    fn set_companions(&self, windows: Vec<isize>) {
        CaptureOverlay::set_companions(self, windows);
    }
}

/// What reaches the capture from the overlay and the chrome.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Input(Input),
    /// Only send the view again: the overlay waits for an answer to `Esc`.
    Answer,
    /// A window of the chrome got its handle.
    Companions,
    /// The overlay is up; this window of it has the keyboard.
    Ready(isize),
    Gone(CloseReason),
    /// One second of the countdown.
    Tick,
}

/// `None` for what the capture does not use.
pub(crate) fn translate(event: OverlayEvent) -> Option<Event> {
    let key = |code: u16, shift: bool, control: bool| {
        Key::from_virtual(code).map(|key| Input::Key {
            key,
            shift,
            control,
        })
    };
    let input = match event {
        OverlayEvent::Moved { at, .. } => Input::Moved { at },
        OverlayEvent::Pressed {
            button: Button::Left,
            at,
            clicks,
            modifiers,
        } => Input::Pressed {
            at,
            clicks,
            control: modifiers.control,
        },
        OverlayEvent::Released {
            button: Button::Left,
            at,
            modifiers,
        } => Input::Released {
            at,
            control: modifiers.control,
        },
        OverlayEvent::DragLost => Input::DragLost,
        OverlayEvent::KeyDown {
            key: code,
            modifiers,
            ..
        } => {
            // `Esc` and `Enter` act on release; `Esc` must still be answered at once.
            if Key::from_virtual(code).is_some_and(Key::acts_on_release) {
                return (Key::from_virtual(code) == Some(Key::Escape)).then_some(Event::Answer);
            }
            key(code, modifiers.shift, modifiers.control)?
        }
        OverlayEvent::KeyUp {
            key: code,
            modifiers,
        } => {
            if !Key::from_virtual(code).is_some_and(Key::acts_on_release) {
                return None;
            }
            key(code, modifiers.shift, modifiers.control)?
        }
        OverlayEvent::Ready { window } => return Some(Event::Ready(window)),
        OverlayEvent::Closed(reason) => return Some(Event::Gone(reason)),
        OverlayEvent::Pressed { .. }
        | OverlayEvent::Released { .. }
        | OverlayEvent::Wheel { .. } => return None,
    };
    Some(Event::Input(input))
}
