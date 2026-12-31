//! Which key events the hook takes. Pure: the key, the modifiers and what was seen before go
//! in, what to do with the event comes out. No key is stored beyond the three it watches.

use crate::input::Modifiers;

/// What a Windows capture key asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureKey {
    /// Print Screen or Win+Shift+S.
    Capture,
    /// Alt+Print Screen.
    Window,
    /// Win+Shift+R.
    Record,
}

pub(super) const SNAPSHOT: u16 = 0x2C;
const S: u16 = b'S' as u16;
const R: u16 = b'R' as u16;
const WATCHED: [u16; 3] = [SNAPSHOT, S, R];

/// A held key repeats well within this; a later "down" is a new press whose "up" was not seen
/// (an elevated window was in front).
const REPEAT_WITHIN_MS: u32 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Verdict {
    /// Not ours: the event goes on.
    Pass,
    /// Part of a press that was taken: nobody else sees it.
    Swallow,
    /// A press that is taken now.
    Fire(CaptureKey),
}

#[derive(Clone, Copy, Debug, Default)]
struct Down {
    /// The press was taken, so its repeats and its release are too.
    taken: bool,
    /// Time of the last "down".
    at: u32,
}

/// The watched keys that are down.
#[derive(Debug, Default)]
pub(super) struct Keys([Option<Down>; 3]);

impl Keys {
    pub(super) fn watches(key: u16) -> bool {
        WATCHED.contains(&key)
    }

    /// `time` is the event's own, in milliseconds; `held` the modifiers down now.
    pub(super) fn decide(&mut self, key: u16, down: bool, time: u32, held: Modifiers) -> Verdict {
        let Some(slot) = WATCHED.iter().position(|watched| *watched == key) else {
            return Verdict::Pass;
        };
        let before = self.0[slot];
        if !down {
            self.0[slot] = None;
            return if before.is_some_and(|b| b.taken) {
                Verdict::Swallow
            } else {
                Verdict::Pass
            };
        }
        if let Some(mut repeat) = before.filter(|b| time.wrapping_sub(b.at) <= REPEAT_WITHIN_MS) {
            repeat.at = time;
            self.0[slot] = Some(repeat);
            return if repeat.taken {
                Verdict::Swallow
            } else {
                Verdict::Pass
            };
        }
        let fire = meaning(key, held);
        self.0[slot] = Some(Down {
            taken: fire.is_some(),
            at: time,
        });
        fire.map_or(Verdict::Pass, Verdict::Fire)
    }
}

/// Exact modifiers only: anything more belongs to somebody else.
fn meaning(key: u16, held: Modifiers) -> Option<CaptureKey> {
    let Modifiers {
        ctrl,
        alt,
        shift,
        win,
    } = held;
    match (key, ctrl, alt, shift, win) {
        // Win+Print Screen stays with Windows, as does Alt+Shift+Print Screen (high contrast)
        (SNAPSHOT, false, false, false, false) => Some(CaptureKey::Capture),
        (SNAPSHOT, false, true, false, false) => Some(CaptureKey::Window),
        (S, false, false, true, true) => Some(CaptureKey::Capture),
        (R, false, false, true, true) => Some(CaptureKey::Record),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
