//! `[performance.overlay]`. An unusable value costs only its own key.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Hotkey;
use crate::hotkey::optional;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayLayout {
    #[default]
    Compact,
    Expanded,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayCorner {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlaySize {
    Small,
    #[default]
    Medium,
    Large,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayShow {
    #[default]
    Always,
    Fullscreen,
}

/// The monitor the overlay is on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OverlayMonitor {
    /// That of the active window.
    #[default]
    Active,
    /// A fixed one, by device path.
    Device(String),
}

impl Serialize for OverlayMonitor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(match self {
            Self::Active => "active",
            Self::Device(path) => path,
        })
    }
}

impl<'de> Deserialize<'de> for OverlayMonitor {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        match text.as_str() {
            "" => Err(serde::de::Error::custom("empty monitor")),
            "active" => Ok(Self::Active),
            _ => Ok(Self::Device(text)),
        }
    }
}

/// `[performance.overlay]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overlay {
    #[serde(with = "optional")]
    pub toggle_hotkey: Option<Hotkey>,
    pub layout: OverlayLayout,
    /// Metric ids as written. Ids this version does not show are ignored and kept.
    pub metrics: Vec<String>,
    pub corner: OverlayCorner,
    pub monitor: OverlayMonitor,
    /// Percent; a number out of range is clamped.
    #[serde(deserialize_with = "opacity")]
    pub opacity: u8,
    pub size: OverlaySize,
    pub show: OverlayShow,
}

impl Overlay {
    pub const OPACITY: RangeInclusive<u8> = 70..=100;

    /// Tried when the default toggle hotkey is taken.
    pub fn toggle_hotkey_fallback() -> Hotkey {
        "Ctrl+Alt+O"
            .parse()
            .expect("invariant: built-in hotkeys are valid")
    }
}

fn opacity<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    let value = i64::deserialize(deserializer)?;
    let range = Overlay::OPACITY;
    let clamped = value.clamp(i64::from(*range.start()), i64::from(*range.end()));
    u8::try_from(clamped).map_err(serde::de::Error::custom)
}

impl Default for Overlay {
    fn default() -> Self {
        Self {
            toggle_hotkey: Some(
                "Alt+Shift+O"
                    .parse()
                    .expect("invariant: built-in hotkeys are valid"),
            ),
            layout: OverlayLayout::Compact,
            metrics: ["fps", "cpu", "gpu", "gpu_temp", "ram"]
                .map(str::to_owned)
                .to_vec(),
            corner: OverlayCorner::TopLeft,
            monitor: OverlayMonitor::Active,
            opacity: 85,
            size: OverlaySize::Medium,
            show: OverlayShow::Always,
        }
    }
}
