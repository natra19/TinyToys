use tt_core::capture::{Point, Rect};

use super::*;

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

fn monitor() -> Monitor {
    Monitor {
        bounds: rect(0, 0, 1920, 1080),
        work: rect(0, 0, 1920, 1040),
        dpi: 96,
    }
}

fn anchor(selection: Rect) -> Anchor {
    Anchor {
        rect: selection,
        monitor: monitor(),
    }
}

#[test]
fn a_bar_goes_below_then_above_then_inside() {
    let size = (400, 44);
    let below = beside(&anchor(rect(100, 100, 700, 300)), size);
    assert_eq!(below, rect(400, 408, 400, 44));
    let above = beside(&anchor(rect(100, 700, 700, 330)), size);
    assert_eq!(above, rect(400, 648, 400, 44));
    let inside = beside(&anchor(rect(100, 0, 700, 1080)), size);
    assert_eq!(inside, rect(400, 980, 400, 44));
}

#[test]
fn a_bar_stays_on_the_work_area_near_every_edge() {
    let size = (400, 44);
    let room = rect(8, 8, 1904, 1024);
    for selection in [
        rect(0, 0, 24, 24),
        rect(1896, 0, 24, 24),
        rect(0, 1056, 24, 24),
        rect(1896, 1056, 24, 24),
        rect(0, 0, 1920, 1080),
    ] {
        let placed = beside(&anchor(selection), size);
        assert_eq!((placed.width, placed.height), size);
        assert_eq!(placed.intersect(room), Some(placed), "{selection:?}");
    }
}

#[test]
fn a_bar_scales_its_gap_and_works_left_of_the_primary_monitor() {
    let monitor = Monitor {
        bounds: rect(-2560, -200, 2560, 1440),
        work: rect(-2560, -200, 2560, 1400),
        dpi: 144,
    };
    let placed = beside(
        &Anchor {
            rect: rect(-2000, 0, 800, 300),
            monitor,
        },
        (600, 66),
    );
    assert_eq!(placed, rect(-1800, 312, 600, 66));
}

#[test]
fn the_strip_moves_out_of_the_way_of_the_pointer() {
    let mut strip = Strip {
        mode: crate::flow::Mode::Region,
        monitor: monitor(),
        avoid: None,
        has_last: false,
        show_settings: true,
    };
    assert_eq!(place_strip(&strip, (600, 70)), rect(660, 14, 600, 70));
    strip.avoid = Some(Point { x: 900, y: 40 });
    assert_eq!(place_strip(&strip, (600, 70)), rect(660, 956, 600, 70));
}
