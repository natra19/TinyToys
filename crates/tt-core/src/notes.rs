//! Pure logic of Desk Notes: the note file, its Markdown subset, the editor and the placement of
//! note windows. No IO, no Win32. Text offsets are UTF-8 bytes.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::convert::LocalTime;
use crate::fold::contains_folded;

mod block;
mod document;
mod editor;
mod format;
mod inline;
pub mod place;

#[cfg(test)]
mod tests;

pub use block::{Block, Line, Summary, lines, summary};
pub use document::{Document, Meta};
pub use editor::Editor;
pub use format::Format;
pub use inline::{links, styled};

/// Largest note body that can be created, pasted or typed, in bytes of UTF-8.
pub const MAX_NOTE_BYTES: usize = 1 << 20;
pub const MIN_TEXT_SIZE: u8 = 12;
pub const MAX_TEXT_SIZE: u8 = 24;
pub const DEFAULT_TEXT_SIZE: u8 = 14;

/// The text would be over [`MAX_NOTE_BYTES`]. Nothing was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("Text is too large for a note.")]
pub struct TooLarge;

/// Whether `body` matches a search, ignoring case and diacritics. An empty query matches.
pub fn matches(body: &str, query: &str) -> bool {
    contains_folded(body, query)
}

/// Note colour. The first one is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NoteColor {
    #[default]
    Straw,
    Clay,
    Sage,
    Mist,
    Lilac,
    Paper,
}

impl NoteColor {
    pub const ALL: [NoteColor; 6] = [
        NoteColor::Straw,
        NoteColor::Clay,
        NoteColor::Sage,
        NoteColor::Mist,
        NoteColor::Lilac,
        NoteColor::Paper,
    ];

    /// Name in files and settings.
    pub fn key(self) -> &'static str {
        match self {
            NoteColor::Straw => "straw",
            NoteColor::Clay => "clay",
            NoteColor::Sage => "sage",
            NoteColor::Mist => "mist",
            NoteColor::Lilac => "lilac",
            NoteColor::Paper => "paper",
        }
    }

    /// Name shown in the picker.
    pub fn label(self) -> &'static str {
        match self {
            NoteColor::Straw => "Straw",
            NoteColor::Clay => "Clay",
            NoteColor::Sage => "Sage",
            NoteColor::Mist => "Mist",
            NoteColor::Lilac => "Lilac",
            NoteColor::Paper => "Paper",
        }
    }

    pub fn from_key(key: &str) -> Option<NoteColor> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }
}

/// Not a note id of the form `yyyyMMdd-HHmmss-xxxx`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("not a note id")]
pub struct InvalidNoteId;

/// `yyyyMMdd-HHmmss-xxxx`: creation time and four lowercase hex digits. It is the file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NoteId {
    // Year, month, day, hour, minute, second: the derived order is the time order.
    time: (u16, u8, u8, u8, u8, u8),
    random: u16,
}

impl NoteId {
    /// Fields outside their range are clamped, so the id always parses back.
    pub fn new(time: LocalTime, random: u16) -> NoteId {
        NoteId {
            time: (
                time.year.min(9999),
                time.month.clamp(1, 12),
                time.day.clamp(1, 31),
                time.hour.min(23),
                time.minute.min(59),
                time.second.min(59),
            ),
            random,
        }
    }

    pub fn created(&self) -> LocalTime {
        let (year, month, day, hour, minute, second) = self.time;
        LocalTime {
            year,
            month,
            day,
            hour,
            minute,
            second,
        }
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (year, month, day, hour, minute, second) = self.time;
        write!(
            f,
            "{year:04}{month:02}{day:02}-{hour:02}{minute:02}{second:02}-{:04x}",
            self.random
        )
    }
}

impl FromStr for NoteId {
    type Err = InvalidNoteId;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = s.as_bytes();
        let shape = bytes.len() == 20
            && bytes.iter().enumerate().all(|(i, b)| match i {
                8 | 15 => *b == b'-',
                16.. => matches!(b, b'0'..=b'9' | b'a'..=b'f'),
                _ => b.is_ascii_digit(),
            });
        if !shape {
            return Err(InvalidNoteId);
        }
        let number = |from: usize, to: usize| s[from..to].parse::<u16>().ok();
        let byte = |from: usize| number(from, from + 2).and_then(|n| u8::try_from(n).ok());
        let time = LocalTime {
            year: number(0, 4).ok_or(InvalidNoteId)?,
            month: byte(4).ok_or(InvalidNoteId)?,
            day: byte(6).ok_or(InvalidNoteId)?,
            hour: byte(9).ok_or(InvalidNoteId)?,
            minute: byte(11).ok_or(InvalidNoteId)?,
            second: byte(13).ok_or(InvalidNoteId)?,
        };
        let random = u16::from_str_radix(&s[16..], 16).map_err(|_| InvalidNoteId)?;
        let id = NoteId::new(time, random);
        // Clamping changed a field: it was out of range.
        if id.created() == time {
            Ok(id)
        } else {
            Err(InvalidNoteId)
        }
    }
}
