//! Turns a key press of the settings window into a hotkey key.
//!
//! The window sees every combination that no one else has taken: global hotkeys (ours are
//! released while recording) and the shortcuts Windows reserves never arrive.

use slint::winit_030::winit::keyboard::{
    Key as Logical, KeyCode, ModifiersState, NamedKey, PhysicalKey,
};
use tt_core::{Key, Modifiers};

/// The modifiers held, as the window's event stream last told them. Asking Windows instead
/// answers for now, when a quick chord may already be released.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Held {
    state: ModifiersState,
    alt_graph: bool,
}

impl Held {
    /// winit's `ModifiersChanged`: left and right keys are one, Win is "super".
    pub(crate) fn changed(&mut self, state: ModifiersState) {
        self.state = state;
    }

    /// winit leaves Ctrl and Alt out of `ModifiersChanged` while `AltGr` is down, but Windows
    /// fires a Ctrl+Alt hotkey for it, so the key itself is followed here.
    pub(crate) fn key(&mut self, logical: &Logical, pressed: bool) {
        if *logical == Logical::Named(NamedKey::AltGraph) {
            self.alt_graph = pressed;
        }
    }

    pub(crate) fn modifiers(self) -> Modifiers {
        [
            (self.state.control_key() || self.alt_graph, Modifiers::CTRL),
            (self.state.super_key(), Modifiers::WIN),
            (self.state.alt_key() || self.alt_graph, Modifiers::ALT),
            (self.state.shift_key(), Modifiers::SHIFT),
        ]
        .into_iter()
        .filter(|(down, _)| *down)
        .fold(Modifiers::NONE, |all, (_, modifier)| all | modifier)
    }
}

/// `logical` is the key without modifiers under the current layout; `physical` is used for
/// layouts without Latin letters. Returns `None` for modifiers and keys a hotkey cannot use.
pub(crate) fn key_of(logical: &Logical, physical: PhysicalKey) -> Option<Key> {
    // the key left of 1 is stored by its place, whatever the layout types with it; another key
    // that types a backquote would register that place instead, so it is refused
    if physical == PhysicalKey::Code(KeyCode::Backquote) {
        return Key::from_name("`");
    }
    match logical {
        Logical::Character(text) => Key::from_name(text)
            .filter(|key| key.name() != "`")
            .or_else(|| key_at(physical)),
        Logical::Named(named) => name_of(*named).and_then(Key::from_name),
        Logical::Dead(_) | Logical::Unidentified(_) => key_at(physical),
    }
}

fn name_of(key: NamedKey) -> Option<&'static str> {
    Some(match key {
        NamedKey::ArrowLeft => "Left",
        NamedKey::ArrowUp => "Up",
        NamedKey::ArrowRight => "Right",
        NamedKey::ArrowDown => "Down",
        NamedKey::Home => "Home",
        NamedKey::End => "End",
        NamedKey::PageUp => "PageUp",
        NamedKey::PageDown => "PageDown",
        NamedKey::Insert => "Insert",
        NamedKey::Delete => "Delete",
        NamedKey::Space => "Space",
        NamedKey::Tab => "Tab",
        NamedKey::Enter => "Enter",
        NamedKey::Backspace => "Backspace",
        NamedKey::F1 => "F1",
        NamedKey::F2 => "F2",
        NamedKey::F3 => "F3",
        NamedKey::F4 => "F4",
        NamedKey::F5 => "F5",
        NamedKey::F6 => "F6",
        NamedKey::F7 => "F7",
        NamedKey::F8 => "F8",
        NamedKey::F9 => "F9",
        NamedKey::F10 => "F10",
        NamedKey::F11 => "F11",
        NamedKey::F12 => "F12",
        NamedKey::F13 => "F13",
        NamedKey::F14 => "F14",
        NamedKey::F15 => "F15",
        NamedKey::F16 => "F16",
        NamedKey::F17 => "F17",
        NamedKey::F18 => "F18",
        NamedKey::F19 => "F19",
        NamedKey::F20 => "F20",
        NamedKey::F21 => "F21",
        NamedKey::F22 => "F22",
        NamedKey::F23 => "F23",
        NamedKey::F24 => "F24",
        _ => return None,
    })
}

/// Keys that only change what other keys mean.
pub(crate) fn is_modifier(logical: &Logical) -> bool {
    matches!(
        logical,
        Logical::Named(
            NamedKey::Control
                | NamedKey::Shift
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
        )
    )
}

/// The letter or digit of a key position on a US keyboard.
fn key_at(physical: PhysicalKey) -> Option<Key> {
    let PhysicalKey::Code(code) = physical else {
        return None;
    };
    const POSITIONS: [(KeyCode, &str); 36] = [
        (KeyCode::KeyA, "A"),
        (KeyCode::KeyB, "B"),
        (KeyCode::KeyC, "C"),
        (KeyCode::KeyD, "D"),
        (KeyCode::KeyE, "E"),
        (KeyCode::KeyF, "F"),
        (KeyCode::KeyG, "G"),
        (KeyCode::KeyH, "H"),
        (KeyCode::KeyI, "I"),
        (KeyCode::KeyJ, "J"),
        (KeyCode::KeyK, "K"),
        (KeyCode::KeyL, "L"),
        (KeyCode::KeyM, "M"),
        (KeyCode::KeyN, "N"),
        (KeyCode::KeyO, "O"),
        (KeyCode::KeyP, "P"),
        (KeyCode::KeyQ, "Q"),
        (KeyCode::KeyR, "R"),
        (KeyCode::KeyS, "S"),
        (KeyCode::KeyT, "T"),
        (KeyCode::KeyU, "U"),
        (KeyCode::KeyV, "V"),
        (KeyCode::KeyW, "W"),
        (KeyCode::KeyX, "X"),
        (KeyCode::KeyY, "Y"),
        (KeyCode::KeyZ, "Z"),
        (KeyCode::Digit0, "0"),
        (KeyCode::Digit1, "1"),
        (KeyCode::Digit2, "2"),
        (KeyCode::Digit3, "3"),
        (KeyCode::Digit4, "4"),
        (KeyCode::Digit5, "5"),
        (KeyCode::Digit6, "6"),
        (KeyCode::Digit7, "7"),
        (KeyCode::Digit8, "8"),
        (KeyCode::Digit9, "9"),
    ];
    POSITIONS
        .iter()
        .find(|(position, _)| *position == code)
        .and_then(|(_, name)| Key::from_name(name))
}

#[cfg(test)]
mod tests;
