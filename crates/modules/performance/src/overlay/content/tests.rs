use super::*;
use crate::overlay::metrics::Value;

fn value(metric: Metric, label: &'static str, text: &str) -> (Metric, State) {
    let text = text.to_owned();
    (metric, State::Value(Value { label, text }))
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
fn compact_joins_the_temperature_and_leaves_out_what_is_unavailable() {
    let content = compose(&Overlay::default(), &states());
    assert_eq!(
        line(&content),
        [
            "CPU 34%",
            "GPU 61%",
            "67°C",
            "RAM n/a",
            "↓ 12 Mbps ↑ 1 Mbps"
        ]
    );
    assert_eq!(
        content.accessible,
        "CPU 34%, GPU 61%, GPU temp 67°C, RAM n/a, Net download 12 Mbps upload 1 Mbps"
    );
}

#[test]
fn expanded_labels_every_row() {
    let settings = Overlay {
        layout: OverlayLayout::Expanded,
        ..Overlay::default()
    };
    let content = compose(&settings, &states());
    assert_eq!(line(&content)[2], "GPU temp 67°C");
    assert_eq!(line(&content)[4], "Net ↓ 12 Mbps ↑ 1 Mbps");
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
}
