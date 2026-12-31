//! What the window draws. Equal content needs no redraw.

use tt_core::settings::{Overlay, OverlayLayout, OverlaySize};

use super::metrics::{Metric, State};

/// Shown when nothing can be drawn.
pub const NO_DATA: &str = "No data";
const MISSING: &str = "n/a";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The metric's id, for its accessible id; `none` for [`NO_DATA`].
    pub id: &'static str,
    /// The label and value in words, also where the label is not drawn.
    pub spoken: String,
    /// Empty where the value speaks for itself.
    pub label: &'static str,
    pub value: String,
    /// The widest value this field can hold: its width.
    pub widest: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Content {
    /// Compact is one line of fields, expanded one row per field.
    pub layout: OverlayLayout,
    pub size: OverlaySize,
    pub fields: Vec<Field>,
    pub accessible: String,
}

/// `states` are the chosen metrics in their order.
pub fn compose(settings: &Overlay, states: &[(Metric, State)]) -> Content {
    let compact = settings.layout == OverlayLayout::Compact;
    let mut fields = Vec::new();
    let mut spoken = Vec::new();
    let mut before = None;
    for (metric, state) in states {
        let (label, value) = match state {
            State::Value(value) => (value.label, value.text.clone()),
            State::Missing(label) => (*label, MISSING.to_owned()),
            State::Unavailable(_) => continue,
        };
        let said = speak(*metric, label, &value);
        spoken.push(said.clone());
        // a temperature right after its own load needs no label of its own
        let joined = matches!(
            (before, metric),
            (Some((Metric::Gpu, _)), Metric::GpuTemp)
                | (Some((Metric::Cpu, "CPU")), Metric::CpuTemp)
        );
        let bare = compact && (joined || *metric == Metric::Net);
        before = Some((*metric, label));
        fields.push(Field {
            id: metric.id(),
            spoken: said,
            label: if bare { "" } else { label },
            value,
            widest: metric.widest(),
        });
    }
    if fields.is_empty() {
        fields.push(Field {
            id: "none",
            spoken: NO_DATA.to_owned(),
            label: "",
            value: NO_DATA.to_owned(),
            widest: NO_DATA,
        });
        spoken.push(NO_DATA.to_owned());
    }
    Content {
        layout: settings.layout,
        size: settings.size,
        fields,
        accessible: spoken.join(", "),
    }
}

fn speak(metric: Metric, label: &str, value: &str) -> String {
    let label = match metric {
        Metric::CpuTemp => format!("{label} temperature"),
        Metric::Battery => "Battery".to_owned(),
        Metric::FrameTime => "Frame time".to_owned(),
        _ => label.to_owned(),
    };
    let value = value.replace('↓', "download").replace('↑', "upload");
    format!("{label} {value}")
}

#[cfg(test)]
mod tests;
