//! Keys as the flow knows them, from virtual key codes (overlay) and from Slint's key text
//! (chrome).

use slint::SharedString;
use slint::platform::Key as Named;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Escape,
    Enter,
    Space,
    Tab,
    Delete,
    Left,
    Right,
    Up,
    Down,
    /// A letter in upper case, a digit, `[` or `]`.
    Char(char),
}

impl Key {
    /// Acting on these waits for the release, so that none reaches the window behind.
    pub(crate) fn acts_on_release(self) -> bool {
        matches!(self, Self::Escape | Self::Enter)
    }

    /// A virtual key code. Delete is Backspace as well.
    pub(crate) fn from_virtual(code: u16) -> Option<Self> {
        Some(match code {
            0x1B => Self::Escape,
            0x0D => Self::Enter,
            0x20 => Self::Space,
            0x09 => Self::Tab,
            0x2E | 0x08 => Self::Delete,
            0x25 => Self::Left,
            0x26 => Self::Up,
            0x27 => Self::Right,
            0x28 => Self::Down,
            0x30..=0x39 | 0x41..=0x5A => Self::Char(char::from(code as u8)),
            0x60..=0x69 => Self::Char(char::from(b'0' + (code - 0x60) as u8)),
            0xDB => Self::Char('['),
            0xDD => Self::Char(']'),
            _ => return None,
        })
    }

    /// The text of a Slint key event.
    pub(crate) fn from_text(text: &str) -> Option<Self> {
        let named = |key: Named| SharedString::from(key) == text;
        let key = [
            (Named::Escape, Self::Escape),
            (Named::Return, Self::Enter),
            (Named::Space, Self::Space),
            (Named::Delete, Self::Delete),
            (Named::Backspace, Self::Delete),
            (Named::LeftArrow, Self::Left),
            (Named::RightArrow, Self::Right),
            (Named::UpArrow, Self::Up),
            (Named::DownArrow, Self::Down),
        ]
        .into_iter()
        .find(|(name, _)| named(*name));
        if let Some((_, key)) = key {
            return Some(key);
        }
        let mut chars = text.chars();
        let typed = chars.next().filter(|_| chars.next().is_none())?;
        if typed == ' ' {
            return Some(Self::Space);
        }
        // With Ctrl, a letter arrives as its control code.
        let typed = match typed {
            '\u{1}'..='\u{1a}' => char::from(typed as u8 + b'A' - 1),
            other => other.to_ascii_uppercase(),
        };
        (typed.is_ascii_alphanumeric() || typed == '[' || typed == ']').then_some(Self::Char(typed))
    }
}
