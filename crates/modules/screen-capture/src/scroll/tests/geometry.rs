//! Placement of the panel and the frame, and the small picture.

use tt_core::capture::{Picture, Rect};

use crate::flow::Monitor;
use crate::flow::tests::fake::rect;
use crate::scroll::place;
use crate::scroll::thumb::Strip;

pub(super) const PRIMARY: Monitor = Monitor {
    bounds: Rect {
        origin: tt_core::capture::Point { x: 0, y: 0 },
        width: 1920,
        height: 1080,
    },
    work: Rect {
        origin: tt_core::capture::Point { x: 0, y: 0 },
        width: 1920,
        height: 1040,
    },
    dpi: 96,
};

fn panel_at(region: Rect, monitors: &[Monitor]) -> (Rect, bool) {
    place::panel(region, monitors, |_| (232, 400)).expect("a monitor")
}

#[test]
fn the_panel_goes_right_then_left_below_above() {
    let cases = [
        (rect(300, 100, 700, 500), rect(1013, 100, 232, 400)),
        (rect(900, 800, 1000, 240), rect(655, 640, 232, 400)),
        (rect(100, 100, 1700, 400), rect(100, 513, 232, 400)),
        (rect(100, 500, 1700, 500), rect(100, 87, 232, 400)),
    ];
    for (region, expected) in cases {
        let (at, overlaps) = panel_at(region, &[PRIMARY]);
        assert_eq!((at, overlaps), (expected, false), "{region:?}");
        assert!(at.intersect(region).is_none());
    }
}

#[test]
fn a_region_that_fills_a_monitor_sends_the_panel_to_another() {
    let second = Monitor {
        bounds: rect(1920, 0, 1280, 720),
        work: rect(1920, 0, 1280, 680),
        dpi: 96,
    };
    let (at, overlaps) = panel_at(PRIMARY.bounds, &[PRIMARY, second]);
    assert!(!overlaps);
    assert!(at.intersect(second.work).is_some());
    let (at, overlaps) = panel_at(PRIMARY.bounds, &[PRIMARY]);
    assert!(overlaps, "no place is free");
    assert_eq!(at, rect(1680, 632, 232, 400));
}

#[test]
fn the_frame_and_the_chip_stay_outside_the_region() {
    let region = rect(100, 100, 758, 526);
    for edge in place::edges(region, PRIMARY, true) {
        assert!(edge.intersect(region).is_none(), "{edge:?}");
    }
    assert_eq!(
        place::edges(region, PRIMARY, false)[0],
        rect(97, 97, 764, 3)
    );
    let chip = place::chip(region, PRIMARY, (80, 24)).expect("room above");
    assert!(chip.intersect(region).is_none());
    assert_eq!(place::chip(rect(0, 0, 500, 500), PRIMARY, (80, 24)), None);
}

pub(super) fn flat(width: u32, height: u32, shade: u8) -> Picture {
    let bytes = vec![shade; (width * height * 4) as usize];
    Picture::new(width, height, bytes).expect("whole")
}

#[test]
fn the_small_picture_grows_at_the_bottom_and_loses_its_top() {
    let mut strip = Strip::new(10, 30);
    assert!(strip.picture().is_none());
    assert!(strip.push(&flat(100, 200, 1), 200));
    assert_eq!(strip.picture().expect("rows").height(), 20);
    assert!(!strip.push(&flat(100, 200, 2), 200), "nothing new");
    assert!(strip.push(&flat(100, 200, 2), 300));
    let picture = strip.picture().expect("rows");
    assert_eq!((picture.width(), picture.height()), (10, 30));
    assert_eq!(picture.bgra()[0], 1);
    assert_eq!(*picture.bgra().last().expect("a pixel"), 2);
    // single rows add up
    let mut slow = Strip::new(10, 30);
    slow.push(&flat(100, 200, 1), 200);
    for rows in 201..=300 {
        slow.push(&flat(100, 200, 2), rows);
    }
    assert_eq!(slow.picture().expect("rows").height(), 30);
}
