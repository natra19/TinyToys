//! What the mouse and keyboard do while picking.

use tt_win::input::Modifiers;
use tt_win::screen_pick::probe;
use tt_win::screen_pick::{Cancel, PickEvent};
use tt_win::test_support::{HeldKeys, move_mouse};
use tt_win::window_style::{Point, cursor_position};

use crate::support::*;

const WM_CLOSE: u32 = 0x0010;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const RIGHT: u16 = 0x27;
const LEFT: u16 = 0x25;
const DOWN: u16 = 0x28;
const UP: u16 = 0x26;

#[test]
#[ignore = "uses the desktop"]
fn a_click_picks_on_release_and_the_window_below_sees_nothing() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    let run = start();
    let (PickEvent::Ready { overlay }, up) = run.next() else {
        panic!("expected Ready first");
    };
    assert!(up >= 1 && in_front(overlay));
    let (
        PickEvent::Moved {
            at,
            monitor,
            pixels,
        },
        _,
    ) = run.next()
    else {
        panic!("expected Moved after Ready");
    };
    assert_eq!(at, LINE_AT);
    assert!(monitor.bounds.width > 0 && monitor.dpi >= 96);
    assert_eq!(pixels.center(), Some(LINE));
    assert_eq!(pixels.at(6, 7), Some(BASE));
    assert_eq!(pixels.at(8, 0), Some(BASE));
    button(&session, overlay, false, true);
    run.quiet();
    button(&session, overlay, false, false);
    run.picked(LINE_AT, LINE);
    assert!(
        wait_until(|| in_front(canvas.id())),
        "focus not handed back"
    );
    assert_eq!(canvas.received(), (0, 0, 0));
}

#[test]
#[ignore = "uses the desktop"]
fn a_click_picks_where_the_button_was_released_not_where_the_cursor_is() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let run = start();
    let overlay = run.ready();
    let origin = tt_win::window_style::window_rect(overlay).expect("rect");
    let post = |message, at: Point| {
        assert!(probe::post_mouse(
            overlay,
            message,
            at.x - origin.x,
            at.y - origin.y
        ));
    };
    // A release outside every monitor picks nothing.
    let nowhere = Point {
        x: origin.x - 20_000,
        y: origin.y - 20_000,
    };
    post(WM_LBUTTONDOWN, LINE_AT);
    post(WM_LBUTTONUP, nowhere);
    run.quiet();
    let released = Point {
        x: LINE_AT.x + 15,
        ..LINE_AT
    };
    post(WM_LBUTTONDOWN, LINE_AT);
    post(WM_LBUTTONUP, released);
    assert_eq!(cursor_position().ok(), Some(LINE_AT));
    run.picked(released, BLOCK);
}

#[test]
#[ignore = "uses the desktop"]
fn enter_and_space_pick_on_release_without_leaking() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    for vk in [ENTER, SPACE] {
        let run = start();
        let overlay = run.ready();
        let held = press(&session, overlay, vk);
        held.repeat();
        run.quiet();
        drop(held);
        run.picked(LINE_AT, LINE);
        assert!(wait_until(|| in_front(canvas.id())));
    }
    std::thread::sleep(QUIET);
    assert_eq!(canvas.received(), (0, 0, 0));
}

#[test]
#[ignore = "uses the desktop"]
fn keys_held_from_the_hotkey_do_nothing() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    let target = tt_win::focus::Target::from_window(canvas.id()).expect("canvas");
    let all = Modifiers {
        ctrl: true,
        alt: true,
        shift: true,
        win: false,
    };
    let modifiers = HeldKeys::press(&session, &target, all).expect("modifiers");
    let enter = press(&session, canvas.id(), ENTER);
    let run = start();
    let overlay = run.ready();
    enter.repeat();
    run.quiet();
    drop(enter);
    drop(modifiers);
    run.quiet();
    assert_eq!(cursor_position().ok(), Some(LINE_AT));
    // Alt alone opens no menu, and Esc still works.
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let target = tt_win::focus::Target::from_window(overlay).expect("overlay");
    drop(HeldKeys::press(&session, &target, alt).expect("alt"));
    run.quiet();
    tap(&session, overlay, ESC);
    run.cancelled(Cancel::Asked);
}

fn moved_to(run: &Run, expected: Point) -> Option<tt_core::Rgb> {
    let (event, _) = run.next();
    let PickEvent::Moved { at, pixels, .. } = event else {
        panic!("expected Moved, got {event:?}");
    };
    assert_eq!(at, expected);
    pixels.center()
}

#[test]
#[ignore = "uses the desktop"]
fn arrows_move_one_pixel_and_ten_with_shift() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let run = start();
    let overlay = run.ready();
    let at = |dx, dy| Point {
        x: LINE_AT.x + dx,
        y: LINE_AT.y + dy,
    };
    for (vk, to, color) in [
        (RIGHT, at(1, 0), BASE),
        (LEFT, at(0, 0), LINE),
        (DOWN, at(0, 1), LINE),
        (UP, at(0, 0), LINE),
    ] {
        tap(&session, overlay, vk);
        assert_eq!(moved_to(&run, to), Some(color));
    }
    let target = tt_win::focus::Target::from_window(overlay).expect("overlay");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::NONE
    };
    let held = HeldKeys::press(&session, &target, shift).expect("shift");
    tap(&session, overlay, RIGHT);
    assert_eq!(moved_to(&run, at(10, 0)), Some(BLOCK));
    drop(held);
    tap(&session, overlay, ENTER);
    run.picked(at(10, 0), BLOCK);
}

#[test]
#[ignore = "uses the desktop"]
fn the_mouse_moves_the_reading() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let run = start();
    run.ready();
    let to = Point {
        x: LINE_AT.x + 12,
        y: LINE_AT.y + 40,
    };
    move_mouse(&session, to).expect("move");
    assert_eq!(moved_to(&run, to), Some(BLOCK));
    run.pick.cancel();
    run.cancelled(Cancel::Asked);
}

#[test]
#[ignore = "uses the desktop"]
fn wheel_and_plus_minus_zoom() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let run = start();
    let overlay = run.ready();
    let zoomed = |steps: i32| {
        let (event, _) = run.outcome();
        assert!(
            matches!(event, PickEvent::Zoom(s) if s == steps),
            "{event:?}"
        );
    };
    assert!(in_front(overlay));
    probe::wheel(120);
    zoomed(1);
    probe::wheel(-60);
    run.quiet();
    probe::wheel(-60);
    zoomed(-1);
    for (vk, steps) in [(0xBB, 1), (0x6B, 1), (0xBD, -1), (0x6D, -1)] {
        tap(&session, overlay, vk);
        zoomed(steps);
    }
    tap(&session, overlay, ESC);
    run.cancelled(Cancel::Asked);
}

#[test]
#[ignore = "uses the desktop"]
fn esc_right_click_alt_f4_and_close_cancel() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    let back = || assert!(wait_until(|| in_front(canvas.id())), "focus not back");

    let run = start();
    let overlay = run.ready();
    let esc = press(&session, overlay, ESC);
    run.quiet();
    drop(esc);
    run.cancelled(Cancel::Asked);
    back();

    let run = start();
    let overlay = run.ready();
    button(&session, overlay, true, true);
    run.quiet();
    button(&session, overlay, true, false);
    run.cancelled(Cancel::Asked);
    back();

    let run = start();
    let overlay = run.ready();
    let target = tt_win::focus::Target::from_window(overlay).expect("overlay");
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    let held = HeldKeys::press(&session, &target, alt).expect("alt");
    let f4 = press(&session, overlay, 0x73);
    run.quiet();
    drop(f4);
    run.cancelled(Cancel::Asked);
    drop(held);
    back();

    let run = start();
    let overlay = run.ready();
    assert!(probe::post(overlay, WM_CLOSE, 0));
    run.cancelled(Cancel::Asked);
    back();

    std::thread::sleep(QUIET);
    assert_eq!(canvas.received(), (0, 0, 0));
}
