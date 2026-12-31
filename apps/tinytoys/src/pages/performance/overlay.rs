//! Data and callbacks of the group in `ui/pages/performance-overlay.slint`.

use std::rc::Rc;

use performance::Shared;
use performance::overlay::{Metric, State, Value, compose};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_core::settings::{
    Overlay, OverlayCorner, OverlayLayout, OverlayMonitor, OverlayShow, OverlaySize,
};
use tt_win::monitors::Display;

use super::Change;
use crate::ui::{MainWindow, OverlayMetricRow, OverlayPreviewField, PerformanceOverlayState};

/// In the order of the choices.
const LAYOUTS: [OverlayLayout; 2] = [OverlayLayout::Compact, OverlayLayout::Expanded];
const CORNERS: [OverlayCorner; 4] = [
    OverlayCorner::TopLeft,
    OverlayCorner::TopRight,
    OverlayCorner::BottomLeft,
    OverlayCorner::BottomRight,
];
const SIZES: [OverlaySize; 3] = [OverlaySize::Small, OverlaySize::Medium, OverlaySize::Large];
const SHOWS: [OverlayShow; 2] = [OverlayShow::Always, OverlayShow::Fullscreen];

const ACTIVE: &str = "active";
const ACTIVE_NAME: &str = "Monitor of the active window";
const MISSING_NAME: &str = "Missing monitor (the primary is used)";

pub(super) fn wire(
    window: &MainWindow,
    shared: Rc<Shared>,
    save: impl Fn(Change) + Clone + 'static,
) {
    let state = window.global::<PerformanceOverlayState>();
    let module = shared.clone();
    state.on_check_metrics(move || module.check_overlay_metrics());
    state.on_set_shown(move |on| {
        if on != shared.overlay_on() {
            shared.toggle_overlay();
        }
    });
    wire_choices(window, save);
}

type Edit = Box<dyn FnOnce(&mut Overlay)>;

/// A choice out of its list changes nothing.
fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<PerformanceOverlayState>();
    let edit = move |change: Edit| {
        save(Box::new(move |settings| change(&mut settings.overlay)));
    };
    wire_values(window, edit.clone());
    let set = edit.clone();
    state.on_choose_layout(move |at| {
        if let Some(value) = chosen(&LAYOUTS, at) {
            set(Box::new(move |overlay| overlay.layout = value));
        }
    });
    let set = edit.clone();
    state.on_choose_corner(move |at| {
        if let Some(value) = chosen(&CORNERS, at) {
            set(Box::new(move |overlay| overlay.corner = value));
        }
    });
    let set = edit.clone();
    state.on_choose_size(move |at| {
        if let Some(value) = chosen(&SIZES, at) {
            set(Box::new(move |overlay| overlay.size = value));
        }
    });
    state.on_choose_show(move |at| {
        if let Some(value) = chosen(&SHOWS, at) {
            edit(Box::new(move |overlay| overlay.show = value));
        }
    });
}

/// The controls that do not pick from a fixed list.
fn wire_values(window: &MainWindow, edit: impl Fn(Edit) + Clone + 'static) {
    let state = window.global::<PerformanceOverlayState>();
    let set = edit.clone();
    state.on_set_opacity(move |percent| {
        let range = Overlay::OPACITY;
        let percent = u8::try_from(percent).ok().filter(|p| range.contains(p));
        if let Some(percent) = percent {
            set(Box::new(move |overlay| overlay.opacity = percent));
        }
    });
    let set = edit.clone();
    let weak = window.as_weak();
    state.on_choose_monitor(move |at| {
        let value = weak.upgrade().and_then(|window| {
            let values = window
                .global::<PerformanceOverlayState>()
                .get_monitor_values();
            values.row_data(usize::try_from(at).ok()?)
        });
        if let Some(value) = value {
            let monitor = match value.as_str() {
                ACTIVE => OverlayMonitor::Active,
                path => OverlayMonitor::Device(path.to_owned()),
            };
            set(Box::new(move |overlay| overlay.monitor = monitor));
        }
    });
    state.on_set_metric(move |id, on| {
        let id = id.to_string();
        // ids of later stages stay as they are
        edit(Box::new(move |overlay| {
            overlay.metrics.retain(|kept| *kept != id);
            if on {
                overlay.metrics.push(id);
            }
        }));
    });
}

fn chosen<T: Copy>(choices: &[T], at: i32) -> Option<T> {
    usize::try_from(at)
        .ok()
        .and_then(|at| choices.get(at))
        .copied()
}

fn position<T: PartialEq>(choices: &[T], value: &T) -> i32 {
    let at = choices.iter().position(|choice| choice == value);
    at.and_then(|at| i32::try_from(at).ok()).unwrap_or_default()
}

pub(super) fn refresh(window: &MainWindow, settings: &Overlay, shared: &Shared) {
    let state = window.global::<PerformanceOverlayState>();
    state.set_shown(shared.overlay_on());
    state.set_message(shared.overlay_message().unwrap_or_default().into());
    state.set_layout(position(&LAYOUTS, &settings.layout));
    state.set_corner(position(&CORNERS, &settings.corner));
    state.set_size(position(&SIZES, &settings.size));
    state.set_show(position(&SHOWS, &settings.show));
    state.set_opacity(settings.opacity.into());
    let displays = tt_win::monitors::displays().unwrap_or_default();
    show_monitors(window, &settings.monitor, &displays);
    show_metrics(window, settings, |metric| {
        shared.overlay_unavailable(metric)
    });
}

/// Names, values and the position of the stored choice, which is listed also when its
/// monitor is not there.
fn monitor_choices(
    stored: &OverlayMonitor,
    displays: &[Display],
) -> (Vec<String>, Vec<String>, i32) {
    let mut names = vec![ACTIVE_NAME.to_owned()];
    let mut values = vec![ACTIVE.to_owned()];
    for (number, display) in displays.iter().enumerate() {
        let bounds = display.monitor.bounds;
        let primary = if display.primary { ", primary" } else { "" };
        names.push(format!(
            "Monitor {}: {} × {}{primary}",
            number + 1,
            bounds.width,
            bounds.height
        ));
        values.push(display.id.clone());
    }
    let wanted = match stored {
        OverlayMonitor::Active => ACTIVE,
        OverlayMonitor::Device(path) => path,
    };
    if !values.iter().any(|value| value == wanted) {
        names.push(MISSING_NAME.to_owned());
        values.push(wanted.to_owned());
    }
    let current = position(&values, &wanted.to_owned());
    (names, values, current)
}

fn strings(texts: &[String]) -> ModelRc<SharedString> {
    let texts: Vec<SharedString> = texts.iter().map(Into::into).collect();
    ModelRc::new(VecModel::from(texts))
}

fn show_monitors(window: &MainWindow, stored: &OverlayMonitor, displays: &[Display]) {
    let state = window.global::<PerformanceOverlayState>();
    let (names, values, current) = monitor_choices(stored, displays);
    let shown: Vec<String> = state.get_monitor_names().iter().map(Into::into).collect();
    let kept: Vec<String> = state.get_monitor_values().iter().map(Into::into).collect();
    if shown != names || kept != values {
        state.set_monitor_names(strings(&names));
        state.set_monitor_values(strings(&values));
    }
    state.set_monitor(current);
}

fn name(metric: Metric) -> &'static str {
    match metric {
        Metric::Fps => "FPS",
        Metric::FrameTime => "Frame time",
        Metric::Low1 => "1% low",
        Metric::Cpu => "CPU",
        Metric::Gpu => "GPU",
        Metric::CpuTemp => "CPU temperature",
        Metric::GpuTemp => "GPU temperature",
        Metric::CpuPower => "CPU power",
        Metric::GpuPower => "GPU power",
        Metric::Ram => "RAM",
        Metric::Vram => "VRAM",
        Metric::Net => "Network",
        Metric::Fan => "Fan",
        Metric::Battery => "Battery",
    }
}

/// A made-up value: the preview reads nothing from this PC.
fn example(metric: Metric) -> &'static str {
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

/// Rows are changed in place, so that the focused check box stays.
fn show_metrics(
    window: &MainWindow,
    settings: &Overlay,
    unavailable: impl Fn(Metric) -> Option<&'static str>,
) {
    let state = window.global::<PerformanceOverlayState>();
    let rows: Vec<OverlayMetricRow> = Metric::ALL
        .into_iter()
        .map(|metric| OverlayMetricRow {
            id: metric.id().into(),
            name: name(metric).into(),
            checked: settings.metrics.iter().any(|id| id == metric.id()),
            reason: unavailable(metric).unwrap_or_default().into(),
        })
        .collect();
    state.set_any_reason(rows.iter().any(|row| !row.reason.is_empty()));
    let model = state.get_metrics();
    if model.row_count() == rows.len() {
        for (at, row) in rows.into_iter().enumerate() {
            if model.row_data(at).as_ref() != Some(&row) {
                model.set_row_data(at, row);
            }
        }
    } else {
        state.set_metrics(ModelRc::new(VecModel::from(rows)));
    }
    show_preview(window, settings, unavailable);
}

/// The overlay's own composition of made-up values.
fn show_preview(
    window: &MainWindow,
    settings: &Overlay,
    unavailable: impl Fn(Metric) -> Option<&'static str>,
) {
    let states: Vec<(Metric, State)> = performance::overlay::chosen(settings)
        .into_iter()
        .map(|metric| {
            let state = match unavailable(metric) {
                Some(reason) => State::Unavailable(reason),
                None => State::Value(Value {
                    label: metric.label(),
                    text: example(metric).to_owned(),
                }),
            };
            (metric, state)
        })
        .collect();
    let content = compose(settings, &states);
    let fields: Vec<OverlayPreviewField> = content
        .fields
        .iter()
        .map(|field| OverlayPreviewField {
            label: field.label.into(),
            value: field.value.as_str().into(),
        })
        .collect();
    let state = window.global::<PerformanceOverlayState>();
    state.set_preview(ModelRc::new(VecModel::from(fields)));
    state.set_preview_text(content.accessible.into());
}

#[cfg(test)]
mod tests;
