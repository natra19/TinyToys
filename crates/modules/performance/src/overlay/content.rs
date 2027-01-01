//! What the window draws. Equal content needs no redraw.

use tt_core::settings::{
    Overlay, OverlayAccent, OverlayBackground, OverlayCorner, OverlayGraphStyle, OverlayLabels,
    OverlayLayout, OverlaySize,
};

use super::history::{History, SamplePoint};
use super::metrics::{Metric, State, Value, chosen, is_graphed};

/// Shown when nothing can be drawn.
pub const NO_DATA: &str = "No data";
const MISSING: &str = "n/a";

#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// `None` for the [`NO_DATA`] placeholder.
    pub metric: Option<Metric>,
    /// The metric's id, for its accessible id; `none` for [`NO_DATA`].
    pub id: &'static str,
    /// The label and value in words, also where icons are used.
    pub spoken: String,
    /// Always kept with its value (GPU temp keeps its own label even in Strip).
    pub label: &'static str,
    pub value: String,
    /// The widest value this field can hold: its reserved slot width.
    pub widest: &'static str,
    /// Icon index (`Metric::icon_kind`), `-1` for [`NO_DATA`].
    pub icon_kind: i32,
    /// Accent RGB colour for the label, icon and Traces plot.
    pub accent_rgb: [u8; 3],
    /// True when `accent == Load` and CPU/GPU load >= 90% (renders `!` alongside colour).
    pub load_alert: bool,
    /// True only in Traces when this metric has its graph turned on.
    pub graph_enabled: bool,
    /// Right-aligned window of `history_seconds` samples when `graph_enabled`.
    pub history: Vec<SamplePoint>,
    /// Stable Y-axis ceiling when `graph_enabled`.
    pub ceiling: f32,
    /// Screen-reader description of the graph range.
    pub graph_spoken: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub layout: OverlayLayout,
    pub size: OverlaySize,
    pub background: OverlayBackground,
    pub opacity: u8,
    pub accent: OverlayAccent,
    pub labels: OverlayLabels,
    pub graph_style: OverlayGraphStyle,
    pub history_seconds: u8,
    pub corner: OverlayCorner,
    /// True when at least one field in Traces has a graph enabled.
    pub any_graph: bool,
    /// True when no real metric could be drawn (single `No data` field).
    pub empty: bool,
    /// Optional usable logical `(width, height)` of the target monitor for wrapping Strip or
    /// splitting tall Column/Traces lists.
    pub max_logical: Option<(f32, f32)>,
    pub fields: Vec<Field>,
    pub accessible: String,
}

/// Composes display content without history (empty history for Traces, 3-digit FPS slot).
pub fn compose(settings: &Overlay, states: &[(Metric, State)]) -> Content {
    compose_with(settings, states, None, false)
}

/// Composes display content from `states` (chosen metrics in display order), optional
/// 1-second `history`, and whether FPS/1% low has widened to four digits for this session.
pub fn compose_with(
    settings: &Overlay,
    states: &[(Metric, State)],
    history: Option<&History>,
    four_digit_fps: bool,
) -> Content {
    let seconds = settings.history_seconds.as_u8();
    let solo = settings.layout == OverlayLayout::Solo;
    let mut fields = Vec::new();
    let mut spoken = Vec::new();

    for (metric, state) in states {
        let (label, value, load_high) = match state {
            State::Value(v) => (v.label, v.text.clone(), v.load_high),
            State::Missing(label) => (*label, MISSING.to_owned(), false),
            State::Unavailable(_) => continue,
        };
        let load_alert = settings.accent == OverlayAccent::Load && load_high;
        let accent_rgb = metric.accent_rgb(settings.accent, load_high);
        let said = speak(*metric, label, &value, load_alert);
        spoken.push(said.clone());

        let graph_enabled = is_graphed(settings, *metric);
        let (points, ceiling) = if graph_enabled {
            match history {
                Some(h) => h.window(*metric, seconds),
                None => (
                    vec![SamplePoint::Missing; usize::from(seconds)],
                    metric.default_ceiling(),
                ),
            }
        } else {
            (Vec::new(), metric.default_ceiling())
        };
        let graph_spoken = if graph_enabled {
            format!("{}, last {seconds} seconds", metric.range_label(ceiling))
        } else {
            String::new()
        };

        fields.push(Field {
            metric: Some(*metric),
            id: metric.id(),
            spoken: said,
            label,
            value,
            widest: metric.widest(four_digit_fps),
            icon_kind: metric.icon_kind(),
            accent_rgb,
            load_alert,
            graph_enabled,
            history: points,
            ceiling,
            graph_spoken,
        });

        if solo {
            break;
        }
    }

    let empty = fields.is_empty();
    if empty {
        fields.push(Field {
            metric: None,
            id: "none",
            spoken: NO_DATA.to_owned(),
            label: "",
            value: NO_DATA.to_owned(),
            widest: NO_DATA,
            icon_kind: -1,
            accent_rgb: [0xD9, 0xE2, 0xEF],
            load_alert: false,
            graph_enabled: false,
            history: Vec::new(),
            ceiling: 1.0,
            graph_spoken: String::new(),
        });
        spoken.push(NO_DATA.to_owned());
    }

    let any_graph = fields.iter().any(|field| field.graph_enabled);
    Content {
        layout: settings.layout,
        size: settings.size,
        background: settings.background,
        opacity: settings.opacity,
        accent: settings.accent,
        labels: settings.labels,
        graph_style: settings.graph_style,
        history_seconds: seconds,
        corner: settings.corner,
        any_graph,
        empty,
        max_logical: None,
        fields,
        accessible: spoken.join(", "),
    }
}

/// Synthetic example text for one metric (used by the settings page preview; reads nothing
/// from this PC).
pub fn example_text(metric: Metric) -> &'static str {
    match metric {
        Metric::Fps => "144",
        Metric::FrameTime => "6.9 ms",
        Metric::Low1 => "98",
        Metric::Cpu => "34%",
        Metric::Gpu => "61%",
        Metric::CpuTemp => "58°C",
        Metric::GpuTemp => "67°C",
        Metric::CpuPower => "28 W",
        Metric::GpuPower => "54 W",
        Metric::Ram => "9.2 GB",
        Metric::Vram => "3.1 GB",
        Metric::Net => "↓ 12 Mbps ↑ 1 Mbps",
        Metric::Fan => "2400 rpm",
        Metric::Battery => "76%",
    }
}

/// Composes synthetic preview content with deterministic history for the settings page.
pub fn preview_content(
    settings: &Overlay,
    unavailable: impl Fn(Metric) -> Option<&'static str>,
) -> Content {
    let states: Vec<(Metric, State)> = chosen(settings)
        .into_iter()
        .map(|metric| {
            let state = match unavailable(metric) {
                Some(reason) => State::Unavailable(reason),
                None => State::Value(Value::plain(
                    metric.label(),
                    example_text(metric).to_owned(),
                )),
            };
            (metric, state)
        })
        .collect();
    let history = History::synthetic();
    compose_with(settings, &states, Some(&history), false)
}

fn speak(metric: Metric, label: &str, value: &str, load_alert: bool) -> String {
    let label = match metric {
        Metric::CpuTemp if label == "Zone" => "Zone temperature".to_owned(),
        Metric::Battery => "Battery".to_owned(),
        Metric::FrameTime => "Frame time".to_owned(),
        _ => label.to_owned(),
    };
    let value = value.replace('↓', "download").replace('↑', "upload");
    if load_alert {
        format!("{label} {value}, high load")
    } else {
        format!("{label} {value}")
    }
}

#[cfg(test)]
mod tests;
