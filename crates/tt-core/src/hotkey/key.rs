//! The non-modifier keys a hotkey can use, with their Windows virtual-key codes.

/// A key a hotkey can use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    virtual_key: u16,
    name: &'static str,
}

const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
const DIGITS: &str = "0123456789";

#[rustfmt::skip]
const FUNCTION_NAMES: [&str; 24] = [
    "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    "F13", "F14", "F15", "F16", "F17", "F18", "F19", "F20", "F21", "F22", "F23", "F24",
];
const VK_F1: u16 = 0x70;

#[rustfmt::skip]
const NAMED_KEYS: [(&str, u16); 25] = [
    ("Left", 0x25), ("Up", 0x26), ("Right", 0x27), ("Down", 0x28),
    ("Home", 0x24), ("End", 0x23), ("PageUp", 0x21), ("PageDown", 0x22),
    ("Insert", 0x2D), ("Delete", 0x2E),
    ("Space", 0x20), ("Tab", 0x09), ("Enter", 0x0D), ("Backspace", 0x08),
    (";", 0xBA), ("=", 0xBB), (",", 0xBC), ("-", 0xBD), (".", 0xBE), ("/", 0xBF),
    ("`", 0xC0), ("[", 0xDB), ("\\", 0xDC), ("]", 0xDD), ("'", 0xDE),
];

impl Key {
    /// Looks a key up by name, ignoring case.
    pub fn from_name(name: &str) -> Option<Self> {
        all_keys().find(|key| key.name.eq_ignore_ascii_case(name))
    }

    pub fn name(self) -> &'static str {
        self.name
    }

    pub fn virtual_key(self) -> u16 {
        self.virtual_key
    }

    pub(super) fn is_function(self) -> bool {
        FUNCTION_NAMES.contains(&self.name)
    }
}

/// Every supported key.
fn all_keys() -> impl Iterator<Item = Key> {
    // Letters and digits have their ASCII code as virtual-key code.
    let characters = [LETTERS, DIGITS].into_iter().flat_map(|set| {
        set.char_indices().map(move |(at, character)| Key {
            virtual_key: character as u16,
            name: &set[at..=at],
        })
    });
    let functions = (VK_F1..)
        .zip(FUNCTION_NAMES)
        .map(|(virtual_key, name)| Key { virtual_key, name });
    let named = NAMED_KEYS
        .into_iter()
        .map(|(name, virtual_key)| Key { virtual_key, name });
    characters.chain(functions).chain(named)
}
