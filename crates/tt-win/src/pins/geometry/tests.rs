use super::*;

const MONITOR: Rect = rect(0, 0, 1920, 1080);

const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn shape(frame: Rect, monitor: Rect, maximised: bool) -> Shape {
    Shape {
        frame,
        monitor,
        maximised,
        captioned: true,
    }
}

#[test]
fn thickness_follows_the_dpi() {
    assert_eq!(thickness_px(2, 96), 2);
    assert_eq!(thickness_px(2, 120), 3);
    assert_eq!(thickness_px(2, 192), 4);
    assert_eq!(thickness_px(1, 120), 1);
    assert_eq!(thickness_px(8, 192), 16);
}

#[test]
fn thickness_is_kept_in_range() {
    assert_eq!(thickness_px(0, 96), 1);
    assert_eq!(thickness_px(200, 96), 8);
}

#[test]
fn the_border_lies_outside_the_frame() {
    let border = border_rect(shape(rect(100, 100, 600, 400), MONITOR, false), 3);
    assert_eq!(border, Some(rect(97, 97, 606, 406)));
}

#[test]
fn negative_coordinates_work() {
    let left = rect(-2560, -200, 2560, 1440);
    let border = border_rect(shape(rect(-2000, -100, 800, 600), left, false), 4);
    assert_eq!(border, Some(rect(-2004, -104, 808, 608)));
}

#[test]
fn a_maximised_window_gets_the_border_inside() {
    let frame = rect(0, 0, 1920, 1040);
    assert_eq!(border_rect(shape(frame, MONITOR, true), 2), Some(frame));
}

#[test]
fn a_maximised_window_over_a_hidden_taskbar_keeps_its_border() {
    assert_eq!(border_rect(shape(MONITOR, MONITOR, true), 2), Some(MONITOR));
}

#[test]
fn no_border_over_a_full_screen_window() {
    assert_eq!(border_rect(shape(MONITOR, MONITOR, false), 2), None);
    let borderless = Shape {
        captioned: false,
        ..shape(MONITOR, MONITOR, true)
    };
    assert_eq!(border_rect(borderless, 2), None);
}

#[test]
fn no_border_around_nothing() {
    assert_eq!(
        border_rect(shape(rect(5, 5, 0, 10), MONITOR, false), 2),
        None
    );
}

#[test]
fn the_hole_leaves_a_frame_of_the_thickness() {
    assert_eq!(hole(606, 406, 3), rect(3, 3, 600, 400));
    assert_eq!(hole(4, 4, 3), rect(3, 3, 0, 0));
}
