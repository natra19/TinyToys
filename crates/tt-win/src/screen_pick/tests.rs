use tt_core::Rgb;
use tt_core::color::loupe::SIDE;

use super::input::{Action, Keys, Wheel};
use super::sample::{Picture, around, color_at, step};
use crate::window_style::{Point, Rect};

const ENTER: u16 = 0x0D;
const ESC: u16 = 0x1B;
const SPACE: u16 = 0x20;
const LEFT: u16 = 0x25;
const DOWN: u16 = 0x28;
const F4: u16 = 0x73;

fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// A picture whose pixel (column, row) is Rgb(column, row, 9).
fn numbered(width: i32, height: i32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [9, y as u8, x as u8, 0]))
        .collect()
}

#[test]
fn colors_are_read_from_the_monitor_under_the_point() {
    let (left, right) = (numbered(20, 10), numbered(30, 20));
    let pictures = [
        Picture {
            bounds: rect(-20, 5, 20, 10),
            bgra: &left,
        },
        Picture {
            bounds: rect(0, 0, 30, 20),
            bgra: &right,
        },
    ];
    assert_eq!(color_at(&pictures, at(-20, 5)), Some(Rgb(0, 0, 9)));
    assert_eq!(color_at(&pictures, at(-1, 14)), Some(Rgb(19, 9, 9)));
    assert_eq!(color_at(&pictures, at(29, 19)), Some(Rgb(29, 19, 9)));
    for off in [at(-21, 5), at(-1, 4), at(-1, 15), at(30, 0), at(0, 20)] {
        assert_eq!(color_at(&pictures, off), None, "{off:?}");
    }
}

#[test]
fn pixels_around_a_corner_are_none_off_screen_and_cross_monitors() {
    let (left, right) = (numbered(20, 10), numbered(30, 20));
    let pictures = [
        Picture {
            bounds: rect(-20, 0, 20, 10),
            bgra: &left,
        },
        Picture {
            bounds: rect(0, 0, 30, 20),
            bgra: &right,
        },
    ];
    let pixels = around(&pictures, at(0, 0));
    let half = SIDE / 2;
    assert_eq!(pixels.center(), Some(Rgb(0, 0, 9)));
    assert_eq!(pixels.at(half - 1, half), Some(Rgb(19, 0, 9)));
    assert_eq!(pixels.at(half, half - 1), None);
    assert_eq!(pixels.at(0, SIDE - 1), Some(Rgb(13, 7, 9)));
}

#[test]
fn a_cursor_step_crosses_monitors_and_stops_at_dead_corners() {
    // The right monitor is lower and there is nothing above or below it.
    let monitors = [rect(-100, 0, 100, 50), rect(0, 20, 100, 100)];
    assert_eq!(step(&monitors, at(-1, 30), 1, 0), at(0, 30));
    assert_eq!(step(&monitors, at(-5, 30), 10, 0), at(5, 30));
    assert_eq!(step(&monitors, at(-1, 10), 1, 0), at(-1, 10));
    assert_eq!(step(&monitors, at(-5, 10), 10, 0), at(-1, 10));
    assert_eq!(step(&monitors, at(-100, 0), -10, 0), at(-100, 0));
    assert_eq!(step(&monitors, at(50, 115), 0, 10), at(50, 119));
    assert_eq!(step(&monitors, at(3, 20), 0, -1), at(3, 20));
}

#[test]
fn keys_that_end_the_picking_act_on_release() {
    for (vk, action) in [
        (ENTER, Action::Pick),
        (SPACE, Action::Pick),
        (ESC, Action::Cancel),
    ] {
        let mut keys = Keys::default();
        assert_eq!(keys.press(vk, false, false, false), None);
        assert_eq!(keys.press(vk, true, false, false), None);
        assert_eq!(keys.release(vk), Some(action));
        assert_eq!(keys.release(vk), None);
    }
}

#[test]
fn a_key_held_from_before_does_nothing() {
    let mut keys = Keys::default();
    for vk in [ENTER, SPACE, ESC, LEFT] {
        assert_eq!(keys.press(vk, true, true, false), None);
        assert_eq!(keys.release(vk), None);
    }
}

#[test]
fn arrows_step_at_once_and_repeat() {
    let mut keys = Keys::default();
    let one = Some(Action::Step(-1, 0));
    assert_eq!(keys.press(LEFT, false, false, false), one);
    assert_eq!(keys.press(LEFT, true, false, false), one);
    assert_eq!(
        keys.press(DOWN, false, true, false),
        Some(Action::Step(0, 10))
    );
}

#[test]
fn plus_and_minus_zoom_from_both_blocks() {
    let mut keys = Keys::default();
    for (vk, steps) in [(0xBB, 1), (0x6B, 1), (0xBD, -1), (0x6D, -1)] {
        assert_eq!(
            keys.press(vk, false, false, false),
            Some(Action::Zoom(steps))
        );
    }
}

#[test]
fn f4_cancels_only_with_alt() {
    let mut keys = Keys::default();
    keys.press(F4, false, false, false);
    assert_eq!(keys.release(F4), None);
    keys.press(F4, false, false, true);
    assert_eq!(keys.release(F4), Some(Action::Cancel));
}

#[test]
fn wheel_movement_adds_up_to_notches() {
    let mut wheel = Wheel::default();
    assert_eq!(wheel.turn(120), 1);
    assert_eq!(wheel.turn(-240), -2);
    assert_eq!((wheel.turn(50), wheel.turn(50), wheel.turn(50)), (0, 0, 1));
    // The 30 left over is dropped when the direction changes.
    assert_eq!((wheel.turn(-90), wheel.turn(-30)), (0, -1));
}

#[test]
fn debug_of_a_picked_event_shows_no_color() {
    let event = super::PickEvent::Picked {
        at: at(3, 4),
        color: Rgb(201, 202, 203),
    };
    let text = format!("{event:?}");
    for channel in ["201", "202", "203"] {
        assert!(!text.contains(channel), "{text}");
    }
}
