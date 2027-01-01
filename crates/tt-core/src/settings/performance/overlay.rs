//! `[performance.overlay]`. An unusable value costs only its own key.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::Hotkey;
use crate::hotkey::optional;

/// Default checked metrics of a new install, in display order.
pub const DEFAULT_METRICS: [&str; 6] = ["fps", "cpu", "cpu_temp", "gpu", "gpu_temp", "ram"];

/// Default order of a new install: checked defaults first, then the remaining known ids.
pub const DEFAULT_ORDER: [&str; 14] = [
    "fps",
    "cpu",
    "cpu_temp",
    "gpu",
    "gpu_temp",
    "ram",
    "frametime",
    "low1",
    "cpu_power",
    "gpu_power",
    "vram",
    "net",
    "fan",
    "battery",
];

/// Fixed order of legacy files that predate the `order` key (`Metric::ALL` order).
pub const LEGACY_ORDER: [&str; 14] = [
    "fps",
    "frametime",
    "low1",
    "cpu",
    "gpu",
    "cpu_temp",
    "gpu_temp",
    "cpu_power",
    "gpu_power",
    "ram",
    "vram",
    "net",
    "fan",
    "battery",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayLayout {
    /// Strip (stored as `compact`).
    #[default]
    Compact,
    /// Column (stored as `expanded`).
    Expanded,
    Traces,
    Solo,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayCorner {
    #[default]
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleRight,
    BottomLeft,
    BottomCenter,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayBackground {
    #[default]
    Panel,
    Faint,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayAccent {
    #[default]
    Metric,
    Single,
    Load,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayLabels {
    #[default]
    Text,
    Icons,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayGraphStyle {
    #[default]
    Line,
    Bars,
}

/// Seconds shown in Traces graphs: 15, 30 or 60.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum OverlayHistorySeconds {
    Fifteen,
    #[default]
    Thirty,
    Sixty,
}

impl OverlayHistorySeconds {
    pub fn as_u8(self) -> u8 {
        u8::from(self)
    }
}

impl TryFrom<u8> for OverlayHistorySeconds {
    type Error = &'static str;

    fn try_from(seconds: u8) -> Result<Self, Self::Error> {
        match seconds {
            15 => Ok(Self::Fifteen),
            30 => Ok(Self::Thirty),
            60 => Ok(Self::Sixty),
            _ => Err("expected 15, 30 or 60"),
        }
    }
}

impl From<OverlayHistorySeconds> for u8 {
    fn from(seconds: OverlayHistorySeconds) -> Self {
        match seconds {
            OverlayHistorySeconds::Fifteen => 15,
            OverlayHistorySeconds::Thirty => 30,
            OverlayHistorySeconds::Sixty => 60,
        }
    }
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
    /// Display order of metric ids. Unknown ids are kept; duplicates are ignored visually.
    pub order: Vec<String>,
    /// Metric ids that draw a graph in the Traces layout. Unknown ids are kept.
    pub graphs: Vec<String>,
    pub graph_style: OverlayGraphStyle,
    pub history_seconds: OverlayHistorySeconds,
    pub background: OverlayBackground,
    /// Percent; a number out of range is clamped.
    #[serde(deserialize_with = "opacity")]
    pub opacity: u8,
    pub size: OverlaySize,
    pub accent: OverlayAccent,
    pub labels: OverlayLabels,
    pub corner: OverlayCorner,
    /// Signed logical pixel offsets from the chosen anchor (+right, +down).
    pub offset_x: i32,
    pub offset_y: i32,
    pub monitor: OverlayMonitor,
    pub show: OverlayShow,
}

impl Overlay {
    pub const OPACITY: RangeInclusive<u8> = 70..=100;
    pub const OFFSET: RangeInclusive<i32> = -4000..=4000;

    /// Tried when the default toggle hotkey is taken.
    pub fn toggle_hotkey_fallback() -> Hotkey {
        "Ctrl+Alt+O"
            .parse()
            .expect("invariant: built-in hotkeys are valid")
    }

    /// Order used when loading a legacy settings file that has no `order` key.
    pub fn legacy_order() -> Vec<String> {
        LEGACY_ORDER.map(str::to_owned).to_vec()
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
            metrics: DEFAULT_METRICS.map(str::to_owned).to_vec(),
            order: DEFAULT_ORDER.map(str::to_owned).to_vec(),
            graphs: DEFAULT_ORDER.map(str::to_owned).to_vec(),
            graph_style: OverlayGraphStyle::Line,
            history_seconds: OverlayHistorySeconds::Thirty,
            background: OverlayBackground::Panel,
            opacity: 85,
            size: OverlaySize::Medium,
            accent: OverlayAccent::Metric,
            labels: OverlayLabels::Text,
            corner: OverlayCorner::TopLeft,
            offset_x: 0,
            offset_y: 0,
            monitor: OverlayMonitor::Active,
            show: OverlayShow::Always,
        }
    }
}
