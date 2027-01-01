use tt_core::settings::{OverlayHistorySeconds, OverlayLayout};

use super::*;
use crate::overlay::history::History;
use crate::overlay::metrics::Value;

fn value(metric: Metric, label: &'static str, text: &str) -> (Metric, State) {
    let text = text.to_owned();
    (metric, State::Value(Value::plain(label, text)))
}

fn line(content: &Content) -> Vec<String> {
    content
        .fields
        .iter()
        .map(|field| format!("{} {}", field.label, field.value).trim().to_owned())
        .collect()
}

fn states() -> Vec<(Metric, State)> {
    vec![
        value(Metric::Cpu, "CPU", "34%"),
        value(Metric::Gpu, "GPU", "61%"),
        value(Metric::GpuTemp, "GPU temp", "67°C"),
        (Metric::CpuPower, State::Unavailable("no meter")),
        (Metric::Ram, State::Missing("RAM")),
        value(Metric::Net, "Net", "↓ 12 Mbps ↑ 1 Mbps"),
    ]
}

#[test]
fn every_label_stays_and_what_is_unavailable_is_left_out() {
    for layout in [OverlayLayout::Compact, OverlayLayout::Expanded] {
        let settings = Overlay {
            layout,
            ..Overlay::default()
        };
        let content = compose(&settings, &states());
        assert_eq!(
            line(&content),
            [
                "CPU 34%",
                "GPU 61%",
                "GPU temp 67°C",
                "RAM n/a",
                "Net ↓ 12 Mbps ↑ 1 Mbps"
            ]
        );
        assert_eq!(
            content.accessible,
            "CPU 34%, GPU 61%, GPU temp 67°C, RAM n/a, Net download 12 Mbps upload 1 Mbps"
        );
    }
}

#[test]
fn a_field_keeps_its_width_and_nothing_drawn_says_no_data() {
    let low = compose(&Overlay::default(), &[value(Metric::Cpu, "CPU", "3%")]);
    assert_eq!(low.fields[0].widest, "100%");
    let none = compose(
        &Overlay::default(),
        &[(Metric::Battery, State::Unavailable("none"))],
    );
    assert_eq!(line(&none), [NO_DATA]);
    assert_eq!(none.accessible, NO_DATA);
    assert!(none.empty);
}

#[test]
fn fps_takes_a_fourth_digit_only_once_it_is_needed() {
    let states = [value(Metric::Fps, "FPS", "144")];
    let three = compose(&Overlay::default(), &states);
    assert_eq!(three.fields[0].widest, "999");
    let four = compose_with(&Overlay::default(), &states, None, true);
    assert_eq!(four.fields[0].widest, "9999");
}

#[test]
fn solo_takes_the_first_reading_it_can_draw() {
    let settings = Overlay {
        layout: OverlayLayout::Solo,
        ..Overlay::default()
    };
    let mut states = states();
    states.insert(0, (Metric::Fps, State::Unavailable("off")));
    let content = compose(&settings, &states);
    assert_eq!(line(&content), ["CPU 34%"]);
}

#[test]
fn graphs_hold_the_window_of_history_in_traces_only() {
    let history = History::synthetic();
    for layout in [OverlayLayout::Compact, OverlayLayout::Traces] {
        let settings = Overlay {
            layout,
            history_seconds: OverlayHistorySeconds::Fifteen,
            ..Overlay::default()
        };
        let content = compose_with(&settings, &states(), Some(&history), false);
        let traced = layout == OverlayLayout::Traces;
        assert_eq!(content.any_graph, traced);
        let points = content.fields[0].history.len();
        assert_eq!(points, if traced { 15 } else { 0 });
    }
}
