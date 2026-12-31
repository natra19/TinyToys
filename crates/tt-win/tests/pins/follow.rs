//! Pinning, and the border following its window.

use std::process::{Command, Stdio};
use std::time::Duration;

use tt_win::pins::{BorderStyle, PinEvent, UnpinReason, probe};
use tt_win::test_support::{OwnWindow, click, pump_until, type_text};
use tt_win::window_style::{Point, move_window, set_topmost};

use crate::support::{STYLE, Window, desktop, outside, rect, start, wait_until};

#[test]
#[ignore = "uses the real desktop"]
fn pins_above_another_window_and_lets_clicks_through_the_border() {
    let Some(session) = desktop() else { return };
    let below = Window::at(100, 100, 900, 700);
    let pinned = Window::at(300, 250, 400, 300);
    assert!(pinned.test.focus());
    let found = tt_win::pins::candidate().expect("candidate");
    assert_eq!(found.window, pinned.id);
    assert!(!found.topmost && !found.elevated && found.owners.is_empty());
    let exe = std::env::current_exe().expect("exe");
    assert_eq!(exe.file_name().and_then(|n| n.to_str()), Some(&*found.exe));
    assert!(found.title.starts_with("tt-test-"));

    let pins = start(STYLE);
    assert_eq!(probe::hook_count(), 0);
    pins.pin(pinned.id);
    assert!(probe::topmost(pinned.id) && probe::marked(pinned.id));
    assert!(probe::hook_count() > 0);

    assert!(below.test.focus());
    let border = pins.border();
    assert!(wait_until(|| probe::visible(border)
        && probe::is_above(pinned.id, below.id)
        && probe::is_above(border, pinned.id)));
    let area = probe::rect(border);
    assert_eq!(area, outside(pinned.id, 4));
    let (bounds, middle) = probe::region(border);
    assert_eq!((bounds.width, bounds.height), (area.width, area.height));
    assert!(!middle, "the middle must be cut out");

    // The top edge: at the sides the pinned window's own invisible resize margin
    // lies under the border and takes the click.
    let on_border = Point {
        x: area.x + area.width / 2,
        y: area.y + 1,
    };
    assert_eq!(probe::window_at(on_border), below.id);
    below.test.set_text("abc");
    below.test.select_all();
    let target = below.test.target().expect("target");
    click(&session, &target, on_border).expect("click");
    type_text(&session, &target, "x").expect("type");
    // The click moved the caret, so the typed text did not replace the selection.
    assert!(wait_until(|| below.test.text().len() == 4));

    pins.pins.unpin(pinned.id);
    assert_eq!(
        pins.next(),
        PinEvent::Unpinned {
            window: pinned.id,
            reason: UnpinReason::Asked
        }
    );
    assert!(!probe::topmost(pinned.id) && !probe::marked(pinned.id));
    assert!(probe::borders().is_empty());
    assert_eq!(probe::hook_count(), 0);
}

#[test]
#[ignore = "uses the real desktop"]
fn the_border_follows_move_resize_maximise_and_minimise() {
    let Some(_session) = desktop() else { return };
    let window = Window::at(200, 200, 500, 350);
    assert!(window.test.focus());
    let pins = start(STYLE);
    pins.pin(window.id);
    let border = pins.border();
    let follows =
        || wait_until(|| probe::visible(border) && probe::rect(border) == outside(window.id, 4));
    assert!(follows(), "after pinning");

    move_window(window.id, rect(350, 260, 500, 350)).expect("move");
    assert!(follows(), "after a move");
    move_window(window.id, rect(350, 260, 640, 420)).expect("resize");
    assert!(follows(), "after a resize");

    probe::maximise(window.id);
    assert!(wait_until(|| probe::rect(border) == probe::frame(window.id)));
    assert!(probe::visible(border) && probe::is_above(border, window.id));
    probe::restore(window.id);
    assert!(follows(), "after restoring from maximised");

    probe::minimise(window.id);
    assert!(wait_until(|| !probe::visible(border)));
    probe::restore(window.id);
    assert!(follows(), "after restoring from minimised");
    assert!(probe::topmost(window.id), "still pinned");

    pins.pins.set_style(BorderStyle {
        show: false,
        ..STYLE
    });
    assert!(wait_until(|| !probe::visible(border)));
    pins.pins.set_style(BorderStyle {
        thickness: 8,
        ..STYLE
    });
    assert!(wait_until(
        || probe::visible(border) && probe::rect(border) == outside(window.id, 8)
    ));

    probe::set_title(window.id, "tt-test renamed");
    assert_eq!(
        pins.next(),
        PinEvent::TitleChanged {
            window: window.id,
            title: "tt-test renamed".into()
        }
    );
    assert!(pins.events.try_recv().is_err(), "nothing else was reported");
}

const ENV: &str = "TT_TEST_DEMOTE";

/// The helper process that takes a window out of the topmost band.
#[test]
#[ignore = "entry point of a helper process"]
fn demoter_process() {
    if let Some(window) = std::env::var(ENV).ok().and_then(|v| v.parse().ok()) {
        set_topmost(window, false).expect("drop topmost");
    }
}

fn drop_topmost_from_another_process(window: isize) {
    let status = Command::new(std::env::current_exe().expect("exe"))
        .args(["follow::demoter_process", "--exact", "--ignored"])
        .env(ENV, window.to_string())
        .stdout(Stdio::null())
        .status()
        .expect("demoter");
    assert!(status.success());
}

#[test]
#[ignore = "uses the real desktop"]
fn closing_hiding_and_losing_topmost_end_the_pin() {
    let Some(_session) = desktop() else { return };
    let pins = start(STYLE);
    let ended = |window, reason| {
        assert_eq!(pins.next(), PinEvent::Unpinned { window, reason });
        assert!(probe::borders().is_empty());
        assert_eq!(probe::hook_count(), 0);
    };

    let closed = Window::at(200, 200, 400, 300);
    pins.pin(closed.id);
    probe::close(closed.id);
    ended(closed.id, UnpinReason::Gone);

    let hidden = Window::at(200, 200, 400, 300);
    pins.pin(hidden.id);
    probe::hide(hidden.id);
    ended(hidden.id, UnpinReason::Gone);
    assert!(!probe::topmost(hidden.id) && !probe::marked(hidden.id));

    let lost = Window::at(200, 200, 400, 300);
    assert!(lost.test.focus());
    pins.pin(lost.id);
    // No focus change: the z-order change alone must be noticed.
    drop_topmost_from_another_process(lost.id);
    ended(lost.id, UnpinReason::LostTopmost);
    assert!(!probe::marked(lost.id));
}

#[test]
#[ignore = "uses the real desktop"]
fn refuses_windows_it_must_not_touch() {
    let Some(_session) = desktop() else { return };
    let own = OwnWindow::open().expect("own window");
    assert!(own.focus());
    assert_eq!(tt_win::pins::candidate(), None, "our own process");

    let topmost = Window::at(200, 200, 400, 300);
    set_topmost(topmost.id, true).expect("topmost");
    assert!(probe::describe(topmost.id).is_some_and(|c| c.topmost));
    let pins = start(STYLE);
    pins.pins.pin(topmost.id);
    assert_eq!(pins.next(), PinEvent::PinFailed { window: topmost.id });
    assert!(probe::topmost(topmost.id), "left as the program had it");
    assert!(!probe::marked(topmost.id));
    pins.pins.pin(0);
    assert_eq!(pins.next(), PinEvent::PinFailed { window: 0 });
    pins.pins.unpin(topmost.id);
    pump_until(Duration::from_millis(200), || false);
    assert!(pins.events.try_recv().is_err() && probe::topmost(topmost.id));
}
