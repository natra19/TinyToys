//! Data and callbacks of the group in `ui/pages/performance-overlay.slint`.

use std::rc::Rc;

use performance::Shared;
use performance::overlay::{
    Metric, Surroundings, compose_scene, measure_text, ordered, preview_content,
};
use performance::overlay_surface;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use tt_core::settings::{
    Overlay, OverlayAccent, OverlayBackground, OverlayCorner, OverlayGraphStyle,
    OverlayHistorySeconds, OverlayLabels, OverlayLayout, OverlayMonitor, OverlayShow, OverlaySize,
};
use tt_win::monitors::Display;

use super::Change;
use crate::ui::{
    MainWindow, OverlayCard, OverlayItem, OverlayMetricRow, OverlaySurfaceData,
    PerformanceOverlayState, Tokens,
};

/// In the order of the choices; the name of each card and the end of its accessible id.
const LAYOUTS: [OverlayLayout; 4] = [
    OverlayLayout::Compact,
    OverlayLayout::Expanded,
    OverlayLayout::Traces,
    OverlayLayout::Solo,
];
const CARDS: [(&str, &str); 4] = [
    ("Strip", "compact"),
    ("Column", "expanded"),
    ("Traces", "traces"),
    ("Solo", "solo"),
];
/// A card shows this many of the chosen readings.
const CARD_READINGS: usize = 3;
const CORNERS: [OverlayCorner; 8] = [
    OverlayCorner::TopLeft,
    OverlayCorner::TopCenter,
    OverlayCorner::TopRight,
    OverlayCorner::MiddleLeft,
    OverlayCorner::MiddleRight,
    OverlayCorner::BottomLeft,
    OverlayCorner::BottomCenter,
    OverlayCorner::BottomRight,
];
const BACKGROUNDS: [OverlayBackground; 3] = [
    OverlayBackground::Panel,
    OverlayBackground::Faint,
    OverlayBackground::None,
];
const SIZES: [OverlaySize; 3] = [OverlaySize::Small, OverlaySize::Medium, OverlaySize::Large];
const ACCENTS: [OverlayAccent; 3] = [
    OverlayAccent::Metric,
    OverlayAccent::Single,
    OverlayAccent::Load,
];
const LABELS: [OverlayLabels; 2] = [OverlayLabels::Text, OverlayLabels::Icons];
const GRAPH_STYLES: [OverlayGraphStyle; 2] = [OverlayGraphStyle::Line, OverlayGraphStyle::Bars];
const HISTORIES: [OverlayHistorySeconds; 3] = [
    OverlayHistorySeconds::Fifteen,
    OverlayHistorySeconds::Thirty,
    OverlayHistorySeconds::Sixty,
];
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

/// Stores the entry of `choices` at the chosen position; out of the list changes nothing.
fn pick<T: Copy + 'static>(
    choices: &'static [T],
    edit: impl Fn(Edit) + Clone + 'static,
    store: fn(&mut Overlay, T),
) -> impl Fn(i32) + 'static {
    move |at| {
        if let Some(value) = chosen(choices, at) {
            edit(Box::new(move |overlay| store(overlay, value)));
        }
    }
}

fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<PerformanceOverlayState>();
    let edit = move |change: Edit| {
        save(Box::new(move |settings| change(&mut settings.overlay)));
    };
    wire_values(window, edit.clone());
    wire_metrics(window, edit.clone());
    state.on_choose_layout(pick(&LAYOUTS, edit.clone(), |o, v| o.layout = v));
    state.on_choose_corner(pick(&CORNERS, edit.clone(), |o, v| o.corner = v));
    state.on_choose_background(pick(&BACKGROUNDS, edit.clone(), |o, v| o.background = v));
    state.on_choose_size(pick(&SIZES, edit.clone(), |o, v| o.size = v));
    state.on_choose_accent(pick(&ACCENTS, edit.clone(), |o, v| o.accent = v));
    state.on_choose_labels(pick(&LABELS, edit.clone(), |o, v| o.labels = v));
    state.on_choose_graph_style(pick(&GRAPH_STYLES, edit.clone(), |o, v| o.graph_style = v));
    state.on_choose_history(pick(&HISTORIES, edit.clone(), |o, v| o.history_seconds = v));
    state.on_choose_show(pick(&SHOWS, edit, |o, v| o.show = v));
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
    state.on_set_offset_x(move |x| {
        if Overlay::OFFSET.contains(&x) {
            set(Box::new(move |overlay| overlay.offset_x = x));
        }
    });
    let set = edit.clone();
    state.on_set_offset_y(move |y| {
        if Overlay::OFFSET.contains(&y) {
            set(Box::new(move |overlay| overlay.offset_y = y));
        }
    });
    let set = edit.clone();
    state.on_reset_offsets(move || {
        set(Box::new(|overlay| {
            (overlay.offset_x, overlay.offset_y) = (0, 0);
        }));
    });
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
            edit(Box::new(move |overlay| overlay.monitor = monitor));
        }
    });
}

/// Adds or removes `id`; ids of later versions stay as they are.
fn keep(list: &mut Vec<String>, id: String, on: bool) {
    list.retain(|kept| *kept != id);
    if on {
        list.push(id);
    }
}

/// Swaps the places of two metrics; unknown ids keep theirs.
fn swap_metrics(overlay: &mut Overlay, one: &str, other: &str) {
    for metric in ordered(overlay) {
        if !overlay.order.iter().any(|kept| kept == metric.id()) {
            overlay.order.push(metric.id().to_owned());
        }
    }
    let at = |wanted: &str| overlay.order.iter().position(|kept| kept == wanted);
    if let (Some(a), Some(b)) = (at(one), at(other)) {
        overlay.order.swap(a, b);
    }
}

fn wire_metrics(window: &MainWindow, edit: impl Fn(Edit) + Clone + 'static) {
    let state = window.global::<PerformanceOverlayState>();
    let set = edit.clone();
    state.on_set_metric(move |id, on| {
        let id = id.to_string();
        set(Box::new(move |overlay| keep(&mut overlay.metrics, id, on)));
    });
    let set = edit.clone();
    state.on_set_graph(move |id, on| {
        let id = id.to_string();
        set(Box::new(move |overlay| keep(&mut overlay.graphs, id, on)));
    });
    state.on_move_metric(move |one, other| {
        let (one, other) = (one.to_string(), other.to_string());
        edit(Box::new(move |overlay| swap_metrics(overlay, &one, &other)));
    });
    let weak = window.as_weak();
    state.on_open_metrics(move |open| {
        if let Some(window) = weak.upgrade() {
            open_metrics(&window, open);
        }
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
    state.set_offset_x(settings.offset_x);
    state.set_offset_y(settings.offset_y);
    state.set_background(position(&BACKGROUNDS, &settings.background));
    state.set_size(position(&SIZES, &settings.size));
    state.set_accent(position(&ACCENTS, &settings.accent));
    state.set_labels(position(&LABELS, &settings.labels));
    state.set_graph_style(position(&GRAPH_STYLES, &settings.graph_style));
    state.set_history(position(&HISTORIES, &settings.history_seconds));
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

/// Changes only the rows that differ, so that the focused control stays.
fn update<T: Clone + PartialEq + 'static>(
    model: ModelRc<T>,
    rows: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if model.row_count() != rows.len() {
        replace(ModelRc::new(VecModel::from(rows)));
        return;
    }
    for (at, row) in rows.into_iter().enumerate() {
        if model.row_data(at).as_ref() != Some(&row) {
            model.set_row_data(at, row);
        }
    }
}

const ON: i32 = 0;
const OFF: i32 = 1;
const NOT_TO_BE_HAD: i32 = 2;

/// The group a row belongs to as it stands now.
fn group(row: &OverlayMetricRow) -> i32 {
    if !row.reason.is_empty() {
        NOT_TO_BE_HAD
    } else if row.checked {
        ON
    } else {
        OFF
    }
}

/// The rows by group, then by the stored order, each with its place in its group.
fn arranged(mut rows: Vec<OverlayMetricRow>) -> Vec<OverlayMetricRow> {
    rows.sort_by_key(|row| (row.group, row.stored));
    for group in [ON, OFF, NOT_TO_BE_HAD] {
        let count = rows.iter().filter(|row| row.group == group).count();
        let count = i32::try_from(count).unwrap_or_default();
        let members = rows.iter_mut().filter(|row| row.group == group);
        for (row, position) in members.zip(1..) {
            (row.position, row.count) = (position, count);
        }
    }
    rows
}

/// Opening sorts the rows anew; from then on a row keeps its group, so that checking a box
/// does not take it from under the pointer.
fn open_metrics(window: &MainWindow, open: bool) {
    let state = window.global::<PerformanceOverlayState>();
    if open {
        let rows = state
            .get_metrics()
            .iter()
            .map(|row| OverlayMetricRow {
                group: group(&row),
                ..row
            })
            .collect();
        update(state.get_metrics(), arranged(rows), |model| {
            state.set_metrics(model);
        });
    }
    state.set_metrics_open(open);
}

fn show_metrics(
    window: &MainWindow,
    settings: &Overlay,
    unavailable: impl Fn(Metric) -> Option<&'static str>,
) {
    let state = window.global::<PerformanceOverlayState>();
    let open = state.get_metrics_open();
    let before: Vec<OverlayMetricRow> = state.get_metrics().iter().collect();
    let has = |list: &[String], metric: Metric| list.iter().any(|id| id == metric.id());
    let order = ordered(settings);
    let total = order.len();
    let rows: Vec<OverlayMetricRow> = order
        .iter()
        .zip(0..)
        .map(|(&metric, stored)| {
            let mut row = OverlayMetricRow {
                id: metric.id().into(),
                name: name(metric).into(),
                checked: has(&settings.metrics, metric),
                graph: has(&settings.graphs, metric),
                reason: unavailable(metric).unwrap_or_default().into(),
                group: OFF,
                stored,
                position: 0,
                count: 0,
            };
            let kept = before
                .iter()
                .find(|old| open && old.id == row.id && old.group != NOT_TO_BE_HAD);
            row.group = match kept {
                Some(old) if row.reason.is_empty() => old.group,
                _ => group(&row),
            };
            row
        })
        .collect();
    let on: Vec<&str> = order
        .into_iter()
        .filter(|&metric| has(&settings.metrics, metric) && unavailable(metric).is_none())
        .map(short_name)
        .collect();
    state.set_chosen_count(format!("{} of {total}", on.len()).into());
    state.set_summary(if on.is_empty() {
        "None chosen".into()
    } else {
        on.join(", ").into()
    });
    update(state.get_metrics(), arranged(rows), |model| {
        state.set_metrics(model);
    });
    show_preview(window, settings, unavailable);
}

/// The name in the summary line.
fn short_name(metric: Metric) -> &'static str {
    match metric {
        Metric::CpuTemp => "CPU temp",
        Metric::GpuTemp => "GPU temp",
        other => name(other),
    }
}

fn surroundings(window: &MainWindow) -> Surroundings {
    let tokens = window.global::<Tokens>();
    let rgb = |color: slint::Color| [color.red(), color.green(), color.blue()];
    Surroundings {
        contrast: tokens
            .get_high_contrast()
            .then(|| (rgb(tokens.get_hc_background()), rgb(tokens.get_hc_text()))),
        solid: !tt_win::backdrop::transparency_effects(),
    }
}

/// The overlay's own drawing of made-up values: the preview and the four cards.
fn show_preview(
    window: &MainWindow,
    settings: &Overlay,
    unavailable: impl Fn(Metric) -> Option<&'static str>,
) {
    let around = surroundings(window);
    let pixels = window.window().scale_factor();
    let scene = |settings: &Overlay| {
        let content = preview_content(settings, &unavailable);
        compose_scene(&content, around, pixels, &measure_text)
    };
    let state = window.global::<PerformanceOverlayState>();
    let (data, items) = overlay_surface!(&scene(settings));
    state.set_preview(data);
    update(state.get_preview_items(), items, |model| {
        state.set_preview_items(model);
    });

    let few: Vec<String> = performance::overlay::chosen(settings)
        .into_iter()
        .filter(|&metric| unavailable(metric).is_none())
        .take(CARD_READINGS)
        .map(|metric| metric.id().to_owned())
        .collect();
    let cards: Vec<OverlayCard> = LAYOUTS
        .into_iter()
        .zip(CARDS)
        .map(|(layout, (name, id))| {
            let sample = Overlay {
                layout,
                metrics: few.clone(),
                ..settings.clone()
            };
            let (data, items) = overlay_surface!(&scene(&sample));
            OverlayCard {
                name: name.into(),
                id: id.into(),
                data,
                items: ModelRc::new(VecModel::from(items)),
            }
        })
        .collect();
    update(state.get_cards(), cards, |model| state.set_cards(model));
}

#[cfg(test)]
mod tests;
