//! One struct per table of `settings.toml`. Keys, ranges and defaults are those of the specs.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};

use super::values::{
    AfterPick, AwakeMode, BorderColor, ColorFormat, NoteColor, Theme, TimeOfDay, ranged,
};
use crate::Hotkey;
use crate::hotkey::optional;

/// Parses a hotkey written in this file.
pub(super) fn built_in(text: &str) -> Hotkey {
    text.parse().expect("invariant: built-in hotkeys are valid")
}

/// `[general]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct General {
    pub start_with_windows: bool,
    pub theme: Theme,
    pub play_sounds: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
}

impl General {
    /// Tried when the default Open TinyToys hotkey is taken.
    pub fn open_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+Shift+Space")
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_with_windows: false,
            theme: Theme::System,
            play_sounds: true,
            open_hotkey: Some(built_in("Alt+Shift+Space")),
        }
    }
}

/// `[advanced_copy]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdvancedCopy {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub popup_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub plain_text_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub markdown_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub json_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub no_line_breaks_paste_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub txt_file_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub html_file_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub png_file_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub append_copy_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub copy_no_line_breaks_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub clear_collection_hotkey: Option<Hotkey>,
    pub append_separator: String,
    pub restore_clipboard: bool,
    #[serde(deserialize_with = "milliseconds")]
    pub restore_delay_ms: u32,
    #[serde(deserialize_with = "milliseconds")]
    pub copy_timeout_ms: u32,
}

impl AdvancedCopy {
    /// Range of `restore_delay_ms` and `copy_timeout_ms`.
    pub const MILLISECONDS: RangeInclusive<u32> = 100..=5000;

    /// Tried when the default popup hotkey is taken.
    pub fn popup_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+V")
    }
}

fn milliseconds<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    ranged(deserializer, AdvancedCopy::MILLISECONDS)
}

impl Default for AdvancedCopy {
    fn default() -> Self {
        Self {
            enabled: true,
            popup_hotkey: Some(built_in("Alt+Shift+V")),
            plain_text_hotkey: Some(built_in("Alt+Shift+P")),
            markdown_hotkey: None,
            json_hotkey: None,
            no_line_breaks_paste_hotkey: None,
            txt_file_hotkey: None,
            html_file_hotkey: None,
            png_file_hotkey: None,
            append_copy_hotkey: Some(built_in("Alt+Shift+C")),
            copy_no_line_breaks_hotkey: Some(built_in("Alt+Shift+X")),
            clear_collection_hotkey: None,
            append_separator: "\r\n".to_owned(),
            restore_clipboard: true,
            restore_delay_ms: 500,
            copy_timeout_ms: 1000,
        }
    }
}

/// `[desk_notes]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeskNotes {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub new_note_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub clipboard_note_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub toggle_all_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub new_checklist_hotkey: Option<Hotkey>,
    #[serde(with = "optional")]
    pub all_notes_hotkey: Option<Hotkey>,
    pub default_color: NoteColor,
    #[serde(deserialize_with = "text_size")]
    pub default_text_size: u8,
    #[serde(deserialize_with = "trash_days")]
    pub trash_days: u16,
}

impl DeskNotes {
    pub const TEXT_SIZE: RangeInclusive<u8> = 12..=24;
    pub const TRASH_DAYS: RangeInclusive<u16> = 1..=365;
}

fn text_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, DeskNotes::TEXT_SIZE)
}

fn trash_days<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, DeskNotes::TRASH_DAYS)
}

impl Default for DeskNotes {
    fn default() -> Self {
        Self {
            enabled: true,
            new_note_hotkey: Some(built_in("Alt+Shift+N")),
            clipboard_note_hotkey: Some(built_in("Alt+Shift+B")),
            toggle_all_hotkey: Some(built_in("Alt+Shift+H")),
            new_checklist_hotkey: None,
            all_notes_hotkey: None,
            default_color: NoteColor::Straw,
            default_text_size: 14,
            trash_days: 30,
        }
    }
}

/// `[always_on_top]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlwaysOnTop {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub toggle_hotkey: Option<Hotkey>,
    pub show_border: bool,
    pub border_color: BorderColor,
    #[serde(deserialize_with = "thickness")]
    pub border_thickness: u8,
    pub play_sound: bool,
    pub excluded_apps: Vec<String>,
}

impl AlwaysOnTop {
    /// Logical pixels.
    pub const BORDER_THICKNESS: RangeInclusive<u8> = 1..=8;

    /// Tried when the default toggle hotkey is taken.
    pub fn toggle_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+T")
    }
}

fn thickness<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, AlwaysOnTop::BORDER_THICKNESS)
}

impl Default for AlwaysOnTop {
    fn default() -> Self {
        Self {
            enabled: true,
            toggle_hotkey: Some(built_in("Alt+Shift+T")),
            show_border: true,
            border_color: BorderColor::Tool,
            border_thickness: 2,
            play_sound: true,
            excluded_apps: vec!["Taskmgr.exe".to_owned()],
        }
    }
}

/// `[color_picker]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ColorPicker {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub pick_hotkey: Option<Hotkey>,
    pub format: ColorFormat,
    pub after_pick: AfterPick,
    #[serde(deserialize_with = "history_size")]
    pub history_size: u8,
}

impl ColorPicker {
    /// 0 keeps no history.
    pub const HISTORY_SIZE: RangeInclusive<u8> = 0..=48;

    /// Tried when the default pick hotkey is taken.
    pub fn pick_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+X")
    }
}

fn history_size<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, ColorPicker::HISTORY_SIZE)
}

impl Default for ColorPicker {
    fn default() -> Self {
        Self {
            enabled: true,
            pick_hotkey: Some(built_in("Win+Shift+X")),
            format: ColorFormat::Hex,
            after_pick: AfterPick::Copy,
            history_size: 12,
        }
    }
}

/// `[awake]`: remembered choices. The active mode is not stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awake {
    pub enabled: bool,
    pub last_mode: AwakeMode,
    #[serde(deserialize_with = "duration")]
    pub duration_minutes: u16,
    pub until_time: TimeOfDay,
    pub keep_screen_on: bool,
    #[serde(with = "optional")]
    pub toggle_hotkey: Option<Hotkey>,
}

impl Awake {
    pub const DURATION_MINUTES: RangeInclusive<u16> = 1..=1440;
}

fn duration<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, Awake::DURATION_MINUTES)
}

impl Default for Awake {
    fn default() -> Self {
        Self {
            enabled: true,
            last_mode: AwakeMode::Indefinite,
            duration_minutes: 60,
            until_time: TimeOfDay::new(18, 0).expect("invariant: 18:00 is a time"),
            keep_screen_on: true,
            toggle_hotkey: None,
        }
    }
}
