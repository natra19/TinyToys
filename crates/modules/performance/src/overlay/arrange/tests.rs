use tt_core::settings::{
    Overlay, OverlayAccent, OverlayCorner, OverlayLabels, OverlayLayout, OverlaySize,
};

use super::*;
use crate::overlay::content::compose;
use crate::overlay::metrics::{State, Value};

/// 0.6 of the size per character.
fn measure(text: &str, size: f32) -> f32 {
    text.chars().count() as f32 * size * 0.6
}

const LAYOUTS: [OverlayLayout; 4] = [
    OverlayLayout::Compact,
    OverlayLayout::Expanded,
    OverlayLayout::Traces,
    OverlayLayout::Solo,
];

#[derive(Clone, Copy)]
enum Data {
    Usual,
    Widest,
    Missing,
}

fn content(settings: &Overlay, count: usize, data: Data) -> Content {
    let states: Vec<(Metric, State)> = Metric::ALL
        .into_iter()
        .take(count)
        .map(|metric| {
            let text = match data {
                Data::Usual => crate::overlay::example_text(metric),
                Data::Widest => metric.widest(false),
                Data::Missing => return (metric, State::Missing(metric.label())),
            };
            let value = Value::plain(metric.label(), text.to_owned());
            (metric, State::Value(value))
        })
        .collect();
    compose(settings, &states)
}

fn of(layout: OverlayLayout) -> Overlay {
    Overlay {
        layout,
        ..Overlay::default()
    }
}

fn boxes(arrangement: &Arrangement) -> Vec<(f32, f32, f32, f32)> {
    let cells = arrangement.cells.iter();
    cells.map(|c| (c.x, c.y, c.width, c.height)).collect()
}

#[test]
fn nothing_moves_when_values_change_and_every_reading_is_placed() {
    for layout in LAYOUTS {
        for count in [1, 5, 14] {
            let settings = of(layout);
            let usual = arrange(&content(&settings, count, Data::Usual), &measure);
            let wide = arrange(&content(&settings, count, Data::Widest), &measure);
            let missing = arrange(&content(&settings, count, Data::Missing), &measure);
            let shown = if layout == OverlayLayout::Solo {
                1
            } else {
                count
            };
            assert_eq!(usual.cells.len(), shown, "{layout:?} {count}");
            assert_eq!(boxes(&usual), boxes(&wide), "{layout:?} {count}");
            assert_eq!(boxes(&usual), boxes(&missing), "{layout:?} {count}");
            let sizes = [&wide, &missing].map(|a| (a.width, a.height));
            assert_eq!(
                sizes,
                [(usual.width, usual.height); 2],
                "{layout:?} {count}"
            );
            for cell in &usual.cells {
                assert!(cell.x + cell.width <= usual.width, "{layout:?} {count}");
                assert!(cell.y + cell.height <= usual.height, "{layout:?} {count}");
            }
        }
    }
}

#[test]
fn the_strip_keeps_a_value_at_its_label_and_fourteen_apart() {
    let settings = of(OverlayLayout::Compact);
    let strip = arrange(&content(&settings, 14, Data::Usual), &measure);
    for pair in strip.cells.windows(2) {
        assert_eq!(pair[1].x, pair[0].x + pair[0].width + 14.0);
    }
    for cell in &strip.cells {
        assert_eq!(cell.value_x, cell.label_width + 6.0);
        assert!(!cell.value_right && !cell.label.is_empty());
    }
}

#[test]
fn a_strip_breaks_before_a_whole_reading_and_tall_lists_split() {
    let mut narrow = content(&of(OverlayLayout::Compact), 14, Data::Usual);
    narrow.max_logical = Some((600.0, 800.0));
    let strip = arrange(&narrow, &measure);
    assert!(strip.width <= 600.0 && strip.scale == 1.0);
    assert!(strip.cells.iter().any(|c| c.y > INSET_Y && c.x == INSET_X));

    for layout in [OverlayLayout::Expanded, OverlayLayout::Traces] {
        let mut short = content(&of(layout), 14, Data::Usual);
        short.max_logical = Some((1900.0, 200.0));
        let table = arrange(&short, &measure);
        assert!(table.height <= 200.0, "{layout:?}");
        assert_eq!(table.cells.len(), 14);
        assert!(table.cells.iter().any(|c| c.x > INSET_X), "{layout:?}");
    }
}

#[test]
fn what_cannot_fit_takes_a_smaller_size_and_then_shrinks() {
    let settings = Overlay {
        size: OverlaySize::Large,
        ..of(OverlayLayout::Expanded)
    };
    let mut tiny = content(&settings, 14, Data::Usual);
    tiny.max_logical = Some((150.0, 80.0));
    let table = arrange(&tiny, &measure);
    assert!(table.scale < 1.0);
    assert_eq!(table.cells.len(), 14);
    assert!(table.cells.iter().all(|c| c.value_size == 12.0));
}

#[test]
fn solo_puts_the_number_at_the_inset_unless_it_is_anchored_right() {
    let left = arrange(&content(&of(OverlayLayout::Solo), 1, Data::Usual), &measure);
    let cell = &left.cells[0];
    assert_eq!((cell.x, cell.value_right), (INSET_X, false));
    assert_eq!(cell.value_width, measure("144", 28.0).ceil() + 2.0);
    assert_eq!(cell.label_x, cell.value_width + 8.0);
    assert_eq!(cell.value_size, 28.0);

    let settings = Overlay {
        corner: OverlayCorner::TopRight,
        ..of(OverlayLayout::Solo)
    };
    let right = arrange(&content(&settings, 1, Data::Usual), &measure);
    let cell = &right.cells[0];
    assert!(cell.value_right);
    assert_eq!(cell.value_width, measure("999", 28.0).ceil() + 2.0);
    assert_eq!(left.width, right.width);
}

#[test]
fn only_traces_has_graphs_and_an_unchecked_one_leaves_its_place_empty() {
    let settings = Overlay {
        graphs: vec!["fps".to_owned()],
        ..of(OverlayLayout::Traces)
    };
    let traces = arrange(&content(&settings, 5, Data::Usual), &measure);
    assert!(traces.cells[0].plot.is_some());
    assert!(traces.cells[1..].iter().all(|c| c.plot.is_none()));
    assert_eq!(traces.cells[0].width, traces.cells[1].width);
    for layout in [
        OverlayLayout::Compact,
        OverlayLayout::Expanded,
        OverlayLayout::Solo,
    ] {
        let other = arrange(&content(&of(layout), 5, Data::Usual), &measure);
        assert!(other.cells.iter().all(|c| c.plot.is_none()), "{layout:?}");
    }
}

#[test]
fn icons_keep_room_for_the_mark_of_a_high_load() {
    let settings = Overlay {
        labels: OverlayLabels::Icons,
        accent: OverlayAccent::Load,
        ..of(OverlayLayout::Compact)
    };
    let states = |high| {
        let mut value = Value::plain("CPU", "34%".to_owned());
        value.load_high = high;
        compose(&settings, &[(Metric::Cpu, State::Value(value))])
    };
    let calm = arrange(&states(false), &measure);
    let loaded = arrange(&states(true), &measure);
    assert_eq!(calm.width, loaded.width);
    assert_eq!(calm.cells[0].label, "");
    assert_eq!(loaded.cells[0].label, "!");
    assert!(calm.cells[0].icon >= 0);
}
