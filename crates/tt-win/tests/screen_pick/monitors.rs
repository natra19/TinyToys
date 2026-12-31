//! Every monitor of this machine, and a magnifier window above the overlay.

use tt_win::screen_pick::probe::{self, Canvas};
use tt_win::screen_pick::{Cancel, PickEvent, place_loupe, style_loupe};
use tt_win::test_support::move_mouse;
use tt_win::window_style::{Point, Rect, window_rect};

use crate::support::*;

const RIGHT: u16 = 0x27;

#[test]
#[ignore = "uses the desktop"]
fn a_click_picks_the_right_pixel_on_every_monitor() {
    let Some(session) = desktop() else { return };
    let monitors = tt_win::monitors::displays().expect("monitors");
    for display in &monitors {
        let bounds = display.monitor.bounds;
        let area = Rect {
            x: bounds.x + 200,
            y: bounds.y + 200,
            ..AREA
        };
        let dot = Rect {
            x: 100,
            y: 100,
            width: 1,
            height: 1,
        };
        let full = Rect { x: 0, y: 0, ..AREA };
        let color = |c: tt_core::Rgb| (c.0, c.1, c.2);
        let canvas =
            Canvas::open(area, &[(full, color(BASE)), (dot, color(LINE))]).expect("canvas");
        focus(canvas.id());
        let at = Point {
            x: area.x + 100,
            y: area.y + 100,
        };
        // Start away from every dot, so that the move to it is reported.
        let away = Point {
            x: LINE_AT.x + 50,
            ..LINE_AT
        };
        move_mouse(&session, away).expect("move");
        let run = start();
        run.ready();
        move_mouse(&session, at).expect("move");
        let (event, _) = run.next();
        let PickEvent::Moved {
            at: seen,
            monitor,
            pixels,
        } = event
        else {
            panic!("expected Moved, got {event:?}");
        };
        assert_eq!((seen, monitor.bounds), (at, bounds));
        assert_eq!(pixels.center(), Some(LINE), "{bounds:?}");
        session.check_user_idle().expect("idle");
        probe::mouse_button(false, true);
        probe::mouse_button(false, false);
        run.picked(at, LINE);
        assert_eq!(canvas.received(), (0, 0, 0));
    }
}

#[test]
#[ignore = "uses the desktop"]
fn arrows_cross_to_the_neighbouring_monitor() {
    let Some(session) = desktop() else { return };
    let monitors = tt_win::monitors::displays().expect("monitors");
    let bounds: Vec<Rect> = monitors.iter().map(|m| m.monitor.bounds).collect();
    let pair = bounds.iter().find_map(|&a| {
        let y = a.y + a.height / 2;
        bounds
            .iter()
            .find(|b| b.x == a.x + a.width && y >= b.y && y < b.y + b.height)
            .map(|b| (Point { x: b.x - 1, y }, b.x))
    });
    let Some((from, edge)) = pair else {
        tt_win::test_support::skip("no two monitors side by side");
        return;
    };
    let canvas = canvas(&session);
    move_mouse(&session, from).expect("move");
    let run = start();
    let overlay = run.ready();
    assert!(window_rect(overlay).expect("rect").x < edge);
    tap(&session, overlay, RIGHT);
    let (event, _) = run.next();
    assert!(
        matches!(event, PickEvent::Moved { at, monitor, .. }
            if at == Point { x: edge, y: from.y } && monitor.bounds.x == edge),
        "{event:?}"
    );
    run.pick.cancel();
    run.cancelled(Cancel::Asked);
    drop(canvas);
}

#[test]
#[ignore = "uses the desktop"]
fn a_loupe_stays_above_the_overlay_and_lets_the_mouse_through() {
    let Some(session) = desktop() else { return };
    let loupe = Canvas::open(
        Rect {
            x: 700,
            width: 100,
            height: 100,
            ..AREA
        },
        &[],
    )
    .expect("loupe");
    style_loupe(loupe.id()).expect("style");
    let canvas = canvas(&session);
    let run = start();
    let overlay = run.ready();
    // Over the cursor, so that the click has to go through it.
    let at = Point {
        x: LINE_AT.x - 20,
        y: LINE_AT.y - 20,
    };
    place_loupe(loupe.id(), at);
    let placed = window_rect(loupe.id()).expect("rect");
    assert_eq!((placed.x, placed.y, placed.width), (at.x, at.y, 100));
    assert!(probe::is_above(loupe.id(), overlay));
    assert!(in_front(overlay), "the loupe took the focus");
    button(&session, overlay, false, true);
    button(&session, overlay, false, false);
    run.picked(LINE_AT, LINE);
    assert_eq!(loupe.received(), (0, 0, 0));
    drop(canvas);
}
