//! `[screen_capture]`: still capture and recording. The last region and the editor's choices are
//! never stored.

use serde::{Deserialize, Serialize};

use super::tables::built_in;
use crate::Hotkey;
use crate::hotkey::optional;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordFormat {
    #[default]
    Mp4,
    Gif,
}

/// Highest frames per second of a recording: 30 or 60.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum FrameRate {
    #[default]
    Thirty,
    Sixty,
}

impl TryFrom<u8> for FrameRate {
    type Error = &'static str;

    fn try_from(frames: u8) -> Result<Self, Self::Error> {
        match frames {
            30 => Ok(Self::Thirty),
            60 => Ok(Self::Sixty),
            _ => Err("expected 30 or 60"),
        }
    }
}

impl From<FrameRate> for u8 {
    fn from(rate: FrameRate) -> Self {
        match rate {
            FrameRate::Thirty => 30,
            FrameRate::Sixty => 60,
        }
    }
}

/// Seconds counted down before a recording starts: 0, 3 or 5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum Countdown {
    None,
    #[default]
    Three,
    Five,
}

impl TryFrom<u8> for Countdown {
    type Error = &'static str;

    fn try_from(seconds: u8) -> Result<Self, Self::Error> {
        match seconds {
            0 => Ok(Self::None),
            3 => Ok(Self::Three),
            5 => Ok(Self::Five),
            _ => Err("expected 0, 3 or 5"),
        }
    }
}

impl From<Countdown> for u8 {
    fn from(countdown: Countdown) -> Self {
        match countdown {
            Countdown::None => 0,
            Countdown::Three => 3,
            Countdown::Five => 5,
        }
    }
}

/// `[screen_capture]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScreenCapture {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub capture_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub repeat_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub card_hotkey: Option<Hotkey>,
    /// The tool takes Print Screen, Alt+Print Screen, Win+Shift+S and Win+Shift+R.
    pub use_windows_keys: bool,
    /// The user has answered whether TinyToys should take the Windows capture keys.
    pub windows_keys_asked: bool,
    /// Captures the window in front; unassigned by default, as Alt+Print Screen does it.
    #[serde(with = "optional")]
    pub capture_window_hotkey: Option<Hotkey>,
    pub show_card: bool,
    pub auto_save: bool,
    /// Empty means `Pictures\TinyToys`.
    pub screenshots_folder: String,
    /// Empty means the first of the Windows user languages.
    pub ocr_language: String,
    #[serde(with = "optional")]
    pub record_hotkey: Option<Hotkey>,
    /// Empty means `Videos\TinyToys`.
    pub recordings_folder: String,
    pub record_format: RecordFormat,
    pub frame_rate: FrameRate,
    pub record_system_audio: bool,
    pub record_microphone: bool,
    /// The cursor and the click rings.
    pub record_clicks: bool,
    pub record_countdown: Countdown,
}

impl ScreenCapture {
    /// Tried when the default capture hotkey is taken.
    pub fn capture_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+Z")
    }

    /// Tried when the default record hotkey is taken.
    pub fn record_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+E")
    }
}

impl Default for ScreenCapture {
    fn default() -> Self {
        Self {
            enabled: true,
            capture_hotkey: Some(built_in("Win+Shift+Z")),
            repeat_hotkey: None,
            card_hotkey: None,
            use_windows_keys: false,
            windows_keys_asked: false,
            capture_window_hotkey: None,
            show_card: true,
            auto_save: false,
            screenshots_folder: String::new(),
            ocr_language: String::new(),
            record_hotkey: Some(built_in("Win+Shift+E")),
            recordings_folder: String::new(),
            record_format: RecordFormat::Mp4,
            frame_rate: FrameRate::Thirty,
            record_system_audio: true,
            record_microphone: false,
            record_clicks: true,
            record_countdown: Countdown::Three,
        }
    }
}

#[cfg(test)]
mod tests;
