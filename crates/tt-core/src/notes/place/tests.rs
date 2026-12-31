use super::*;

fn monitor(id: &str, x: i32, y: i32, width: i32, height: i32, dpi: u32) -> Monitor {
    Monitor {
        id: id.to_owned(),
        work: Rect {
            x,
            y,
            width,
            height,
        },
        dpi,
        primary: x == 0 && y == 0,
    }
}

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn setup() -> Vec<Monitor> {
    vec![
        monitor("main", 0, 0, 1920, 1040, 96),
        monitor("left", -2560, -200, 2560, 1400, 144),
    ]
}

#[test]
fn a_position_comes_back_exactly() {
    let monitors = setup();
    for original in [rect(100, 50, 280, 240), rect(-2000, -100, 421, 363)] {
        let stored = store(original, &monitors).expect("stored");
        assert_eq!(place(&stored, &monitors), Some(original));
    }
    assert_eq!(
        store(rect(-500, 0, 300, 200), &monitors)
            .expect("x")
            .monitor,
        "left"
    );
}

#[test]
fn a_missing_monitor_falls_back_and_the_note_returns_with_it() {
    let monitors = setup();
    let original = rect(-2400, 900, 420, 360);
    let stored = store(original, &monitors).expect("stored");
    let fallback = place(&stored, &monitors[..1]).expect("placed");
    assert_eq!(fallback, rect(107, 733, 280, 240));
    assert_eq!(place(&stored, &monitors), Some(original));
}

#[test]
fn a_changed_scale_rescales_position_and_size() {
    let mut monitors = setup();
    let stored = store(rect(100, 100, 280, 240), &monitors).expect("stored");
    monitors[0].dpi = 144;
    assert_eq!(place(&stored, &monitors), Some(rect(150, 150, 420, 360)));
}

#[test]
fn the_strip_stays_inside_a_resized_monitor() {
    let monitors = setup();
    let stored = store(rect(1600, 1000, 280, 240), &monitors).expect("stored");
    let small = [monitor("main", 0, 0, 800, 600, 96)];
    // The strip is inside; the rest of the note may hang below.
    assert_eq!(place(&stored, &small), Some(rect(520, 568, 280, 240)));
}

#[test]
fn a_work_area_smaller_than_the_note() {
    let stored = store(rect(50, 50, 600, 500), &setup()).expect("stored");
    let tiny = [monitor("main", 0, 0, 160, 100, 96)];
    assert_eq!(place(&stored, &tiny), Some(rect(0, 50, 160, 100)));
    assert_eq!(near_cursor((90, 90), &tiny), Some(rect(0, 0, 160, 100)));
}

#[test]
fn an_unreachable_strip_is_brought_back() {
    let monitors = setup();
    let kept = rect(10, 10, 280, 240);
    assert_eq!(keep_reachable(kept, &monitors), kept);
    assert_eq!(
        keep_reachable(rect(5000, -900, 280, 240), &monitors),
        rect(1640, 0, 280, 240)
    );
    assert_eq!(keep_reachable(kept, &[]), kept);
}

#[test]
fn new_notes_open_on_the_cursor_monitor_inside_the_work_area() {
    let monitors = setup();
    assert_eq!(
        near_cursor((1900, 1030), &monitors),
        Some(rect(1640, 800, 280, 240))
    );
    assert_eq!(
        near_cursor((-10, -10), &monitors),
        Some(rect(-420, -10, 420, 360))
    );
    assert_eq!(near_cursor((0, 0), &[]), None);
}

#[test]
fn extreme_stored_values_do_not_overflow() {
    let stored = Stored {
        monitor: "main".to_owned(),
        dpi: 0,
        x: i32::MAX,
        y: i32::MIN,
        width: -5,
        height: i32::MAX,
    };
    let placed = place(&stored, &setup()).expect("placed");
    assert_eq!(placed, rect(1740, 0, 180, 1040));
    assert_eq!(place(&stored, &[]), None);
}
