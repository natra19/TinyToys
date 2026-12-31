//! `[quick_access]` and `[window_switcher]`: the parts of the app shell with their own hotkeys.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use super::tables::built_in;
use crate::hotkey::optional;
use crate::{Hotkey, Modifiers};

fn default_true() -> bool {
    true
}

/// `[quick_access]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickAccess {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
    /// The rail of TinyToys tools at the side of the popup.
    pub show_tools: bool,
    /// Show the Recent tab content (open windows + apps opened from Quick Access).
    #[serde(default = "default_true")]
    pub recent_enabled: bool,
}

impl QuickAccess {
    /// Tried when the default open hotkey is taken.
    pub fn open_hotkey_fallback() -> Hotkey {
        built_in("Ctrl+Alt+Space")
    }
}

impl Default for QuickAccess {
    fn default() -> Self {
        Self {
            enabled: true,
            show_tools: true,
            recent_enabled: true,
            open_hotkey: Some(built_in("Alt+Space")),
        }
    }
}

/// Layout of the Quick Switch popup (`[window_switcher] layout`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitcherLayout {
    /// Grouped list alongside one large live preview ("Index").
    #[default]
    List,
    /// Grid of live window thumbnails.
    Thumbnails,
    /// Grouped list alone, without a preview pane.
    Compact,
    /// One column per app, with the selected column opened wide ("Spotlight columns").
    Columns,
}

/// `[window_switcher]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowSwitcher {
    pub enabled: bool,
    #[serde(
        serialize_with = "optional::serialize",
        deserialize_with = "without_shift"
    )]
    pub open_hotkey: Option<Hotkey>,
    /// Popup layout; missing or unknown values fall back to `list`.
    #[serde(default)]
    pub layout: SwitcherLayout,
    /// Show tabs of browsers and other supported apps inside Quick Switch.
    #[serde(default = "default_true")]
    pub show_tabs: bool,
    /// A later stage; no UI yet.
    pub use_alt_tab: bool,
}

impl WindowSwitcher {
    /// Why a shortcut with Shift is not accepted.
    pub const SHIFT_REFUSED: &str = "Shift moves back, so the shortcut can't include Shift.";

    /// Shift plus the hotkey moves back, so the hotkey itself cannot use it.
    pub fn refuses(hotkey: Hotkey) -> bool {
        hotkey.modifiers().contains(Modifiers::SHIFT)
    }

    /// Tried when the default open hotkey is taken.
    pub fn open_hotkey_fallback() -> Hotkey {
        built_in("Win+Alt+`")
    }
}

fn without_shift<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Hotkey>, D::Error> {
    let hotkey = optional::deserialize(deserializer)?;
    if hotkey.is_some_and(WindowSwitcher::refuses) {
        return Err(D::Error::custom(WindowSwitcher::SHIFT_REFUSED));
    }
    Ok(hotkey)
}

impl Default for WindowSwitcher {
    fn default() -> Self {
        Self {
            enabled: true,
            open_hotkey: Some(built_in("Alt+`")),
            layout: SwitcherLayout::List,
            show_tabs: true,
            use_alt_tab: false,
        }
    }
}

#[cfg(test)]
mod tests;
