//! The size class the window picks for its paint and layout, and the header strip that must
//! hold the tabs, the tab's own controls and the two buttons at the right end at every width.

use i_slint_backend_testing::ElementQuery;
use slint::ComponentHandle;
use slint::platform::Key;

use super::super::fake::*;
use crate::ui::PerfData;

const COMPACT: i32 = 0;
const REGULAR: i32 = 1;
const WIDE: i32 = 2;

/// Every width from the least up, with the boundaries between the size classes and the
/// strip's own.
const WIDTHS: [u16; 22] = [
    720, 740, 759, 760, 780, 800, 820, 840, 859, 860, 880, 900, 920, 940, 960, 999, 1000, 1100,
    1200, 1279, 1280, 1600,
];

/// One header element's place: its id, the kind of element that is there, its left edge and
/// its width.
type Place = (String, String, f32, f32);

/// One band of widths, up to but not including `until`, and the strip's places measured in
/// it, unsqueezed.
type Band = (u16, Vec<Place>);

/// The least height that keeps the size class the width asks for, so the inset is the
/// largest the width allows: the tightest header of that width.
fn height_for(width: u16) -> u16 {
    if width < 860 {
        480
    } else if width < 1280 {
        560
    } else {
        640
    }
}

fn place(rig: &Rig, id: &str) -> Place {
    let found = rig.element(id);
    let at = found.absolute_position();
    let kind = found.type_name().unwrap_or_default().to_string();
    ((*id).to_owned(), kind, at.x, found.size().width)
}

/// The places of the strip on `tab`: the tab cells, the tab's own controls and the two
/// buttons at the right end.
fn places(rig: &Rig, tab: i32) -> Vec<Place> {
    let mut ids = vec![
        "perf-tab-processes",
        "perf-tab-performance",
        "perf-tab-system",
        "perf-tab-connections",
        "perf-overlay",
        "perf-app-settings",
    ];
    if tab == 1 || tab == 3 {
        ids.extend([
            "perf-interval-1",
            "perf-interval-2",
            "perf-interval-5",
            "perf-pause",
        ]);
    }
    if tab == 2 {
        ids.extend(["sys-refresh", "sys-copy-all"]);
    }
    ids.iter().map(|id| place(rig, id)).collect()
}

/// Nothing of the header overlaps anything else or leaves the window.
fn whole(now: &[Place], width: u16, tab: i32) {
    for (id, _, x, w) in now {
        assert!(
            *x >= 0.0 && x + w <= f32::from(width),
            "{id} leaves the window at {width} on tab {tab}: {} + {}",
            x,
            w
        );
    }
    for (at, (one, _, x1, w1)) in now.iter().enumerate() {
        for (other, _, x2, w2) in now.iter().skip(at + 1) {
            assert!(
                *x1 + *w1 <= *x2 || *x2 + *w2 <= *x1,
                "{one} overlaps {other} at {width} on tab {tab}"
            );
        }
    }
}

/// The natural width of the element that is there now: its own band's reference; the
/// buttons that change their variant take the band that measured it.
fn natural_of(place: &Place, width: u16, bands: &[Band]) -> f32 {
    let (id, kind, _, _) = place;
    let variant =
        id == "perf-overlay" || id == "perf-pause" || id == "sys-refresh" || id == "sys-copy-all";
    if variant {
        return bands
            .iter()
            .flat_map(|(_, row)| row)
            .find(|other| other.0 == *id && other.1 == *kind)
            .expect("a measured variant")
            .3;
    }
    let (_, row) = bands
        .iter()
        .find(|(until, _)| width < *until)
        .expect("a measured band");
    row.iter()
        .find(|other| other.0 == *id)
        .unwrap_or_else(|| panic!("{id} was not measured"))
        .3
}

/// Walks the widths on one tab: every element keeps its natural width, nothing overlaps and
/// nothing leaves the window.
fn fits(rig: &Rig, tab: i32, bands: &[Band]) {
    for width in WIDTHS {
        rig.resize(width, height_for(width));
        let now = places(rig, tab);
        for place in &now {
            let natural = natural_of(place, width, bands);
            assert!(
                (place.3 - natural).abs() < 0.5,
                "{} is squeezed to {} from {} at {} on tab {tab}",
                place.0,
                place.3,
                natural,
                width
            );
        }
        whole(&now, width, tab);
    }
}

/// The ids and widths of a row, to compare two measurements.
fn widths(row: &[Place]) -> Vec<(String, f32)> {
    row.iter().map(|place| (place.0.clone(), place.3)).collect()
}

/// One band's reference, measured at both of its ends: nothing squeezes when they agree.
fn band(
    rig: &Rig,
    tab: i32,
    until: u16,
    ends: [(u16, u16); 2],
    measure: impl Fn(&Rig, i32) -> Vec<Place>,
) -> Band {
    rig.resize(ends[0].0, ends[0].1);
    let low = measure(rig, tab);
    rig.resize(ends[1].0, ends[1].1);
    let high = measure(rig, tab);
    assert_eq!(
        widths(&low),
        widths(&high),
        "the least width of the band below {until} squeezes tab {tab}"
    );
    (until, high)
}

#[test]
fn the_strip_fits_at_every_width_from_the_least_up() {
    let rig = Rig::testing();
    for (tab, key) in [(0, "1"), (1, "2"), (2, "3"), (3, "4")] {
        rig.press(&[Key::Control], key);
        // the wide strip never squeezes; the narrow band agrees between its own ends
        rig.resize(1600, 900);
        let wide = places(&rig, tab);
        let narrow = band(&rig, tab, 760, [(720, 480), (759, 480)], places);
        let bands = [narrow, (u16::MAX, wide)];
        fits(&rig, tab, &bands);
    }
}

#[test]
fn both_badges_keep_the_strip_whole() {
    let rig = Rig::testing();
    let data = rig.window.ui().global::<PerfData<'_>>();
    data.set_frozen(true);
    data.set_paused(true);
    // the badges stand in the row too
    let with_badges = |rig: &Rig, tab: i32| {
        let mut row = places(rig, tab);
        for label in ["Frozen", "Paused"] {
            let found = ElementQuery::from_root(rig.window.ui())
                .match_accessible_label(label)
                .find_first()
                .unwrap_or_else(|| panic!("no {label} badge"));
            let at = found.absolute_position();
            let kind = found.type_name().unwrap_or_default().to_string();
            row.push((label.to_owned(), kind, at.x, found.size().width));
        }
        row
    };
    for (tab, key) in [(1, "2"), (3, "4")] {
        rig.press(&[Key::Control], key);
        // the middle band is the strip's narrow look: the tabs lose their icons
        rig.resize(1600, 900);
        let wide = with_badges(&rig, tab);
        let middle = band(&rig, tab, 1000, [(800, 480), (999, 560)], with_badges);
        let narrow = band(&rig, tab, 760, [(720, 480), (759, 480)], with_badges);
        let bands = [narrow, middle, (u16::MAX, wide)];
        fits(&rig, tab, &bands);
    }
}

#[test]
fn the_size_class_follows_both_sides() {
    let rig = Rig::testing();
    for (width, height, class) in [
        (960, 640, REGULAR),
        (860, 560, REGULAR),
        (859, 640, COMPACT),
        (960, 559, COMPACT),
        (1600, 500, COMPACT),
        (1280, 640, WIDE),
        (1279, 900, REGULAR),
        (1600, 600, REGULAR),
    ] {
        rig.resize(width, height);
        assert_eq!(
            rig.window.ui().get_size_class(),
            class,
            "{width} x {height}"
        );
    }
}
