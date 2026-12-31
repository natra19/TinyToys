//! What keys and the wheel mean while picking. No Win32 calls.

use std::collections::HashMap;

const VK_RETURN: u16 = 0x0D;
const VK_SHIFT_STEP: i32 = 10;
const VK_ESCAPE: u16 = 0x1B;
const VK_SPACE: u16 = 0x20;
const VK_LEFT: u16 = 0x25;
const VK_UP: u16 = 0x26;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;
const VK_ADD: u16 = 0x6B;
const VK_SUBTRACT: u16 = 0x6D;
const VK_F4: u16 = 0x73;
const VK_OEM_PLUS: u16 = 0xBB;
const VK_OEM_MINUS: u16 = 0xBD;
/// One notch of a wheel.
const WHEEL_NOTCH: i32 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Pick,
    Cancel,
    Step(i32, i32),
    /// Positive is closer.
    Zoom(i32),
}

/// Keys whose first press was seen here. A key that was already down when picking
/// started only ever arrives as a repeat or a release, and so does nothing.
#[derive(Default)]
pub(super) struct Keys {
    /// Key to what its release does.
    down: HashMap<u16, Option<Action>>,
}

impl Keys {
    /// Acts at once for steps and zoom. Keys that end the picking act on release,
    /// so that no repeat or release of theirs reaches the window behind.
    pub(super) fn press(
        &mut self,
        vk: u16,
        repeat: bool,
        shift: bool,
        alt: bool,
    ) -> Option<Action> {
        if repeat && !self.down.contains_key(&vk) {
            return None;
        }
        let step = if shift { VK_SHIFT_STEP } else { 1 };
        let at_once = match vk {
            VK_LEFT => Some(Action::Step(-step, 0)),
            VK_RIGHT => Some(Action::Step(step, 0)),
            VK_UP => Some(Action::Step(0, -step)),
            VK_DOWN => Some(Action::Step(0, step)),
            VK_ADD | VK_OEM_PLUS => Some(Action::Zoom(1)),
            VK_SUBTRACT | VK_OEM_MINUS => Some(Action::Zoom(-1)),
            _ => None,
        };
        let on_release = match vk {
            VK_RETURN | VK_SPACE => Some(Action::Pick),
            VK_ESCAPE => Some(Action::Cancel),
            VK_F4 if alt => Some(Action::Cancel),
            _ => None,
        };
        if !repeat {
            self.down.insert(vk, on_release);
        }
        at_once
    }

    pub(super) fn release(&mut self, vk: u16) -> Option<Action> {
        self.down.remove(&vk).flatten()
    }
}

/// Collects wheel movement until it makes whole notches.
#[derive(Default)]
pub(super) struct Wheel {
    rest: i32,
}

impl Wheel {
    /// Whole steps reached by this movement; positive is away from the user.
    pub(super) fn turn(&mut self, delta: i32) -> i32 {
        // A change of direction starts over.
        if delta.signum() != self.rest.signum() {
            self.rest = 0;
        }
        self.rest += delta;
        let steps = self.rest / WHEEL_NOTCH;
        self.rest %= WHEEL_NOTCH;
        steps
    }
}
