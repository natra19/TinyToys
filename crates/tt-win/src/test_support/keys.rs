//! What the tests pressed, and holding modifiers down on purpose.

use std::sync::atomic::{AtomicU8, Ordering::SeqCst};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, VIRTUAL_KEY,
};

use super::input::{guard, send};
use super::session::DesktopSession;
use crate::focus::Target;
use crate::input::{Modifiers, OWN_INPUT, ensure_released, held_modifiers};

/// Modifiers pressed by tests in the current session, one bit each.
static PRESSED: AtomicU8 = AtomicU8::new(0);

fn bits(mods: Modifiers) -> u8 {
    u8::from(mods.ctrl)
        | u8::from(mods.alt) << 1
        | u8::from(mods.shift) << 2
        | u8::from(mods.win) << 3
}

fn from_bits(bits: u8) -> Modifiers {
    Modifiers {
        ctrl: bits & 1 != 0,
        alt: bits & 2 != 0,
        shift: bits & 4 != 0,
        win: bits & 8 != 0,
    }
}

pub(super) fn record_pressed(mods: Modifiers) {
    PRESSED.fetch_or(bits(mods), SeqCst);
}

pub(super) fn forget_pressed() {
    PRESSED.store(0, SeqCst);
}

/// Releases those of `held` that a test pressed, and no others.
pub(super) fn release_pressed(held: Modifiers) {
    events(from_bits(bits(held) & PRESSED.load(SeqCst)), true);
}

/// Sends a press or release of each modifier in one call.
fn events(mods: Modifiers, up: bool) {
    let inputs: Vec<INPUT> = mods
        .keys()
        .map(|vk| {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            if vk == 0x5B {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: VIRTUAL_KEY(vk),
                        wScan: 0,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: OWN_INPUT,
                    },
                },
            }
        })
        .collect();
    if !inputs.is_empty()
        && let Err(error) = send(&inputs)
    {
        super::skip(&format!("modifier events: {error}"));
    }
}

/// Modifiers a test holds down; released on drop, also while unwinding.
pub struct HeldKeys {
    mods: Modifiers,
}

impl HeldKeys {
    /// Presses `mods` while `target` is in front and no modifier is down.
    pub fn press(
        session: &DesktopSession,
        target: &Target,
        mods: Modifiers,
    ) -> Result<Self, String> {
        guard(session, target)?;
        if held_modifiers().any() {
            return Err("a modifier is already down".into());
        }
        record_pressed(mods);
        let held = Self { mods };
        events(mods, false);
        Ok(held)
    }
}

impl Drop for HeldKeys {
    fn drop(&mut self) {
        events(self.mods, true);
        ensure_released(self.mods);
    }
}
