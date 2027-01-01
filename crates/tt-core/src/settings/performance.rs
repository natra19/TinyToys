//! `[performance]`: the hotkey, sampling choices and remembered window state. Sort, filter,
//! pause and expanded groups are not saved.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};

use super::values::ranged;
use crate::Hotkey;
use crate::hotkey::optional;

mod overlay;

pub use overlay::{
    Overlay, OverlayAccent, OverlayBackground, OverlayCorner, OverlayGraphStyle,
    OverlayHistorySeconds, OverlayLabels, OverlayLayout, OverlayMonitor, OverlayShow, OverlaySize,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PerformanceTab {
    #[default]
    Processes,
    Performance,
    System,
    Connections,
}

/// Days the history is kept: 1, 7 or 30.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum HistoryDays {
    One,
    #[default]
    Seven,
    Thirty,
}

impl TryFrom<u8> for HistoryDays {
    type Error = &'static str;

    fn try_from(days: u8) -> Result<Self, Self::Error> {
        match days {
            1 => Ok(Self::One),
            7 => Ok(Self::Seven),
            30 => Ok(Self::Thirty),
            _ => Err("expected 1, 7 or 30"),
        }
    }
}

impl From<HistoryDays> for u8 {
    fn from(days: HistoryDays) -> Self {
        match days {
            HistoryDays::One => 1,
            HistoryDays::Seven => 7,
            HistoryDays::Thirty => 30,
        }
    }
}

/// Seconds between two samples: 1, 2 or 5.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum UpdateSeconds {
    #[default]
    One,
    Two,
    Five,
}

impl TryFrom<u8> for UpdateSeconds {
    type Error = &'static str;

    fn try_from(seconds: u8) -> Result<Self, Self::Error> {
        match seconds {
            1 => Ok(Self::One),
            2 => Ok(Self::Two),
            5 => Ok(Self::Five),
            _ => Err("expected 1, 2 or 5"),
        }
    }
}

impl From<UpdateSeconds> for u8 {
    fn from(seconds: UpdateSeconds) -> Self {
        match seconds {
            UpdateSeconds::One => 1,
            UpdateSeconds::Two => 2,
            UpdateSeconds::Five => 5,
        }
    }
}

/// `[performance]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Performance {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
    pub update_seconds: UpdateSeconds,
    pub group_by_app: bool,
    pub last_tab: PerformanceTab,
    #[serde(deserialize_with = "window_width")]
    pub window_width: u16,
    #[serde(deserialize_with = "window_height")]
    pub window_height: u16,
    pub overlay: Overlay,
    /// Read the firmware's thermal zones where there is no sensor. Off by default: the read
    /// is reported to make some laptops slow the processor until a restart.
    pub firmware_thermal_zones: bool,
    /// Ask disks on a vendor's storage driver, such as Intel RST or VMD, for temperature and
    /// health. Off by default: such a driver may rarely hang the PC.
    pub vendor_disk_queries: bool,
    /// TinyToys added the account to Performance Log Users, so it may remove it again.
    /// Saved before an add is launched; see `perf::fps::added_by_app_before_add`.
    pub fps_added_by_app: bool,
    /// Record load and the busiest processes in the background. Off by default.
    pub record_history: bool,
    pub history_days: HistoryDays,
}

impl Performance {
    /// Logical pixels; the smallest is the minimum window size.
    pub const WINDOW_WIDTH: RangeInclusive<u16> = 720..=u16::MAX;
    pub const WINDOW_HEIGHT: RangeInclusive<u16> = 480..=u16::MAX;

    /// Tried when the default open hotkey is taken.
    pub fn open_hotkey_fallback() -> Hotkey {
        "Ctrl+Alt+M"
            .parse()
            .expect("invariant: built-in hotkeys are valid")
    }
}

fn window_width<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, Performance::WINDOW_WIDTH)
}

fn window_height<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, Performance::WINDOW_HEIGHT)
}

impl Default for Performance {
    fn default() -> Self {
        Self {
            enabled: true,
            open_hotkey: Some(
                "Alt+Shift+M"
                    .parse()
                    .expect("invariant: built-in hotkeys are valid"),
            ),
            update_seconds: UpdateSeconds::One,
            group_by_app: true,
            last_tab: PerformanceTab::Processes,
            window_width: 960,
            window_height: 640,
            overlay: Overlay::default(),
            firmware_thermal_zones: false,
            vendor_disk_queries: false,
            fps_added_by_app: false,
            record_history: false,
            history_days: HistoryDays::Seven,
        }
    }
}

#[cfg(test)]
mod tests;
