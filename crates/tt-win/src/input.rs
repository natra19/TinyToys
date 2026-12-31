//! Modifier state and key chords.

#[cfg(feature = "test-support")]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS,
    KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, LASTINPUTINFO, MAPVK_VK_TO_VSC,
    MapVirtualKeyW, SendInput, VIRTUAL_KEY,
};

use crate::focus::Target;

/// `dwExtraInfo` of every key event this crate injects ("TTKY"), so that the log of a
/// keyboard hook can tell them from those of other programs.
pub(crate) const OWN_INPUT: usize = 0x5454_4B59;

const VK_SHIFT: u16 = 0x10;
const VK_CONTROL: u16 = 0x11;
const VK_ALT: u16 = 0x12;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_RALT: u16 = 0xA5;

/// How often the bounded wait for released modifiers looks again.
const RELEASE_POLL: Duration = Duration::from_millis(10);

/// How long a released modifier may take to read as up.
const RELEASE_CHECK: Duration = Duration::from_millis(100);

/// How long to wait for a readable key state, see [`key_state_readable`].
const BLIND_CHECK: Duration = Duration::from_secs(1);

/// Times [`send_chord`] had to release modifiers a second time.
#[cfg(feature = "test-support")]
pub(crate) static RECOVERED: AtomicUsize = AtomicUsize::new(0);

/// Pause between writing the clipboard and Ctrl+V. Clipboard listeners hold the clipboard
/// right after a write, and the target then pastes nothing. Measured into an Edit control:
/// 1.8% of pastes empty at 50 ms (11 of 600), 0.3% at 200 ms, none of 800 at 250 ms.
pub const PASTE_SETTLE: Duration = Duration::from_millis(250);

/// A set of modifier keys, used for hotkeys and chords.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
}

impl Modifiers {
    pub const NONE: Self = Self {
        ctrl: false,
        alt: false,
        shift: false,
        win: false,
    };
    pub const CTRL: Self = Self {
        ctrl: true,
        ..Self::NONE
    };

    pub fn any(self) -> bool {
        self != Self::NONE
    }

    /// Virtual keys in the order they are pressed.
    pub(crate) fn keys(self) -> impl Iterator<Item = u16> {
        [
            (self.ctrl, VK_CONTROL),
            (self.alt, VK_ALT),
            (self.shift, VK_SHIFT),
            (self.win, VK_LWIN),
        ]
        .into_iter()
        .filter_map(|(on, vk)| on.then_some(vk))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("modifier keys are held")]
    ModifiersHeld,
    #[error("only {sent} of {total} key events were sent")]
    Partial { sent: usize, total: usize },
}

fn down(vk: u16) -> bool {
    #[cfg(feature = "test-support")]
    if crate::test_support::key_state_hidden() {
        return false;
    }
    // SAFETY: no preconditions.
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}

/// Whether an "up" can be believed and injected keys arrive. Neither is true while a
/// window of higher integrity is in front, nor while no window is: Windows then drops
/// injected events without an error and reports every key as up.
fn key_state_readable() -> bool {
    #[cfg(feature = "test-support")]
    if crate::test_support::key_state_hidden() {
        return false;
    }
    Target::foreground().is_some_and(|front| !front.is_above_us())
}

/// Tick of the last input of the session, by the user or injected.
fn last_input() -> u32 {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `info` has its size set. On failure the tick stays 0.
    let _ = unsafe { GetLastInputInfo(&mut info) };
    info.dwTime
}

/// The modifiers that are down right now. All read as up while an elevated window is
/// in front.
pub fn held_modifiers() -> Modifiers {
    Modifiers {
        ctrl: down(VK_CONTROL),
        alt: down(VK_ALT),
        shift: down(VK_SHIFT),
        win: down(VK_LWIN) || down(VK_RWIN),
    }
}

/// Whether the right Alt key is down: AltGr on layouts that have it, where Windows adds a
/// made-up left Ctrl. Reads as up while an elevated window is in front.
pub fn right_alt_down() -> bool {
    down(VK_RALT)
}

/// Waits until no modifier is down. Blocks: call it from a worker thread.
pub fn wait_modifiers_released(timeout: Duration) -> Result<(), InputError> {
    let start = Instant::now();
    while held_modifiers().any() {
        if start.elapsed() >= timeout {
            return Err(InputError::ModifiersHeld);
        }
        thread::sleep(RELEASE_POLL);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyEvent {
    vk: u16,
    up: bool,
}

fn chord_events(mods: Modifiers, vk: u16) -> Vec<KeyEvent> {
    let mut events: Vec<KeyEvent> = mods.keys().map(|vk| KeyEvent { vk, up: false }).collect();
    events.push(KeyEvent { vk, up: false });
    events.push(KeyEvent { vk, up: true });
    events.extend(
        mods.keys()
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|vk| KeyEvent { vk, up: true }),
    );
    events
}

/// Releases still owed after only the first `sent` events reached the system.
fn pending_releases(events: &[KeyEvent], sent: usize) -> Vec<KeyEvent> {
    let mut held: Vec<u16> = Vec::new();
    for event in events.iter().take(sent) {
        if event.up {
            held.retain(|&vk| vk != event.vk);
        } else {
            held.push(event.vk);
        }
    }
    held.into_iter()
        .rev()
        .map(|vk| KeyEvent { vk, up: true })
        .collect()
}

fn to_input(event: KeyEvent) -> INPUT {
    let mut flags = if event.up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    // Win keys and the navigation block are extended keys.
    if matches!(event.vk, VK_LWIN | VK_RWIN | 0x21..=0x28 | 0x2D | 0x2E) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    // SAFETY: no preconditions.
    let scan = unsafe { MapVirtualKeyW(u32::from(event.vk), MAPVK_VK_TO_VSC) } as u16;
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(event.vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OWN_INPUT,
            },
        },
    }
}

fn send(events: &[KeyEvent]) -> usize {
    let inputs: Vec<INPUT> = events.iter().copied().map(to_input).collect();
    // SAFETY: a valid slice with the matching element size.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) as usize }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Down,
    Up,
    /// Reads as up, but the key state is not readable.
    Unknown,
}

fn look(vk: u16) -> Look {
    let before = key_state_readable();
    if down(vk) {
        Look::Down
    } else if before && key_state_readable() {
        Look::Up
    } else {
        Look::Unknown
    }
}

/// What is left of the releases of one chord.
#[derive(Debug, Default, PartialEq, Eq)]
struct Unreleased {
    /// Read as down at the last look.
    down: Vec<u16>,
    /// Not readable at the last look.
    unknown: Vec<u16>,
    /// The key state was unreadable at some look, so time passed unseen.
    was_blind: bool,
}

/// The keys that never read as up while `keep_waiting` allowed looking; it is told
/// whether any key is unreadable. A key seen up once was released; if it reads down
/// later, someone else pressed it.
fn never_released(
    mut keys: Vec<u16>,
    mut look: impl FnMut(u16) -> Look,
    mut keep_waiting: impl FnMut(bool) -> bool,
) -> Unreleased {
    let mut was_blind = false;
    loop {
        let mut left = Unreleased::default();
        for &vk in &keys {
            match look(vk) {
                Look::Up => {}
                Look::Down => left.down.push(vk),
                Look::Unknown => left.unknown.push(vk),
            }
        }
        was_blind |= !left.unknown.is_empty();
        keys.retain(|vk| left.down.contains(vk) || left.unknown.contains(vk));
        if keys.is_empty() || !keep_waiting(!left.unknown.is_empty()) {
            return Unreleased { was_blind, ..left };
        }
    }
}

/// `SendInput` reporting success does not prove delivery: a hook of another program can
/// swallow a release, and Windows drops it when an elevated window comes to the front
/// between press and release. Releases once more those of `mods` that stay down.
///
/// After a time in which the key state was unreadable, a key that is down may be held by
/// the user. It is then released only if there was no input at all since the chord.
pub(crate) fn ensure_released(mods: Modifiers) {
    let start = Instant::now();
    let input_before = last_input();
    let left = never_released(mods.keys().collect(), look, |blind| {
        thread::sleep(RELEASE_POLL);
        start.elapsed() < if blind { BLIND_CHECK } else { RELEASE_CHECK }
    });
    if !left.unknown.is_empty() {
        tracing::warn!("an elevated window is in front; released modifiers may still be down");
    }
    if left.down.is_empty() {
        return;
    }
    if left.was_blind && last_input() != input_before {
        tracing::warn!("a modifier is down, by a lost release or by the user; left alone");
        return;
    }
    tracing::warn!(
        keys = left.down.len(),
        "modifiers stayed down; releasing them again"
    );
    #[cfg(feature = "test-support")]
    RECOVERED.fetch_add(1, Ordering::SeqCst);
    let ups: Vec<KeyEvent> = left
        .down
        .into_iter()
        .map(|vk| KeyEvent { vk, up: true })
        .collect();
    if send(&ups) != ups.len() {
        tracing::error!("could not release modifiers");
    }
}

/// Presses and releases `mods + vk` in one `SendInput` call.
///
/// Sends nothing while any modifier is down, so it never releases a key the user
/// holds, and nothing while an elevated window is in front, which would drop the keys
/// ([`InputError::Partial`] with none sent). After a partial send the keys pressed by
/// this call are released. Afterwards the modifiers of this call are checked to be up;
/// this takes up to 100 ms only when a release was lost, and up to 1 s only when an
/// elevated window came to the front meanwhile.
pub fn send_chord(mods: Modifiers, vk: u16) -> Result<(), InputError> {
    let events = chord_events(mods, vk);
    // Checked first: otherwise a key the user holds could be missed.
    if !key_state_readable() {
        return Err(InputError::Partial {
            sent: 0,
            total: events.len(),
        });
    }
    if held_modifiers().any() {
        return Err(InputError::ModifiersHeld);
    }
    let sent = send(&events);
    if sent == events.len() {
        ensure_released(mods);
        return Ok(());
    }
    let releases = pending_releases(&events, sent);
    if !releases.is_empty() && send(&releases) != releases.len() {
        tracing::error!("could not release keys after a partial send");
    }
    ensure_released(mods);
    Err(InputError::Partial {
        sent,
        total: events.len(),
    })
}

#[cfg(test)]
mod tests;
