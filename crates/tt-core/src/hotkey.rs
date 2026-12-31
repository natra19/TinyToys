//! Hotkeys: a set of modifiers plus one key, with a canonical text form.

mod key;

use std::fmt;
use std::ops::BitOr;
use std::str::FromStr;

pub use key::Key;

/// A set of modifier keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1);
    pub const WIN: Self = Self(2);
    pub const ALT: Self = Self(4);
    pub const SHIFT: Self = Self(8);

    /// Canonical order and names, used for parsing, formatting and key caps.
    const NAMED: [(Self, &'static str); 4] = [
        (Self::CTRL, "Ctrl"),
        (Self::WIN, "Win"),
        (Self::ALT, "Alt"),
        (Self::SHIFT, "Shift"),
    ];

    /// True when every modifier in `other` is in `self`.
    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    fn from_name(name: &str) -> Option<Self> {
        Self::NAMED
            .iter()
            .find(|(_, known)| known.eq_ignore_ascii_case(name))
            .map(|(modifier, _)| *modifier)
    }
}

impl BitOr for Modifiers {
    type Output = Self;

    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// Why a hotkey is not accepted. Never carries the rejected text.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyError {
    #[error("a hotkey needs at least one modifier")]
    NoModifier,
    #[error("a hotkey needs a key besides the modifiers")]
    NoKey,
    #[error("a hotkey has only one key besides the modifiers")]
    TooManyKeys,
    #[error("unknown key name")]
    UnknownKey,
    #[error("a modifier is repeated")]
    RepeatedModifier,
    #[error("Shift alone only works with F1 to F24")]
    ShiftOnly,
    #[error("Windows uses this combination to close windows")]
    Reserved,
}

/// A valid global hotkey. An unassigned hotkey is `Option::<Hotkey>::None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    modifiers: Modifiers,
    key: Key,
}

impl Hotkey {
    pub fn new(modifiers: Modifiers, key: Key) -> Result<Self, HotkeyError> {
        if modifiers == Modifiers::NONE {
            return Err(HotkeyError::NoModifier);
        }
        // Shift with anything else types a character or moves the focus in every program
        if modifiers == Modifiers::SHIFT && !key.is_function() {
            return Err(HotkeyError::ShiftOnly);
        }
        if modifiers == Modifiers::ALT && key.name() == "F4" {
            return Err(HotkeyError::Reserved);
        }
        Ok(Self { modifiers, key })
    }

    pub fn modifiers(self) -> Modifiers {
        self.modifiers
    }

    pub fn key(self) -> Key {
        self.key
    }

    /// Windows virtual-key code of the non-modifier key.
    pub fn virtual_key(self) -> u16 {
        self.key.virtual_key()
    }

    /// Key cap labels in display order, for example `["Win", "Shift", "V"]`.
    pub fn labels(self) -> Vec<&'static str> {
        Modifiers::NAMED
            .iter()
            .filter(|(modifier, _)| self.modifiers.contains(*modifier))
            .map(|(_, name)| *name)
            .chain([self.key.name()])
            .collect()
    }
}

impl fmt::Display for Hotkey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.labels().join("+"))
    }
}

impl FromStr for Hotkey {
    type Err = HotkeyError;

    fn from_str(text: &str) -> Result<Self, HotkeyError> {
        let mut modifiers = Modifiers::NONE;
        let mut key = None;
        for part in text.split('+').map(str::trim) {
            if let Some(modifier) = Modifiers::from_name(part) {
                if modifiers.contains(modifier) {
                    return Err(HotkeyError::RepeatedModifier);
                }
                modifiers = modifiers | modifier;
            } else {
                let parsed = Key::from_name(part).ok_or(HotkeyError::UnknownKey)?;
                if key.replace(parsed).is_some() {
                    return Err(HotkeyError::TooManyKeys);
                }
            }
        }
        Self::new(modifiers, key.ok_or(HotkeyError::NoKey)?)
    }
}

/// Serde form of `Option<Hotkey>`: a string, `""` meaning unassigned.
/// Use with `#[serde(with = "tt_core::hotkey::optional")]`.
pub mod optional {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    use super::Hotkey;

    pub fn serialize<S: Serializer>(
        hotkey: &Option<Hotkey>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match hotkey {
            Some(hotkey) => serializer.collect_str(hotkey),
            None => serializer.serialize_str(""),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Hotkey>, D::Error> {
        let text = String::deserialize(deserializer)?;
        if text.is_empty() {
            return Ok(None);
        }
        text.parse().map(Some).map_err(D::Error::custom)
    }
}

#[cfg(test)]
mod tests;
