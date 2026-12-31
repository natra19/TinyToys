//! Every other way the picking ends, and that nothing is left behind.

use std::time::{Duration, Instant};

use tt_win::screen_pick::probe::{self, Canvas, Fault};
use tt_win::screen_pick::{Cancel, Fail, PickEvent};
use tt_win::test_support::OwnWindow;
use tt_win::window_style::Rect;

use crate::support::*;

const WM_DISPLAYCHANGE: u32 = 0x007E;
const WM_WTSSESSION_CHANGE: u32 = 0x02B1;
const WTS_SESSION_LOCK: usize = 7;

#[test]
#[ignore = "uses the desktop"]
fn focus_loss_cancels_and_leaves_the_focus_there() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let run = start();
    run.ready();
    let area = Rect { x: 700, ..AREA };
    let other = Canvas::open(area, &[]).expect("other window");
    focus(other.id());
    run.cancelled(Cancel::FocusLost);
    std::thread::sleep(QUIET);
    assert!(in_front(other.id()));
}

#[test]
#[ignore = "uses the desktop"]
fn a_display_change_and_a_session_lock_cancel() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    for (message, w, why) in [
        (WM_DISPLAYCHANGE, 0, Cancel::DisplayChanged),
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK, Cancel::Locked),
    ] {
        let run = start();
        let overlay = run.ready();
        assert!(probe::post(overlay, message, w));
        run.cancelled(why);
        assert!(wait_until(|| in_front(canvas.id())));
    }
}

#[test]
#[ignore = "uses the desktop"]
fn injected_failures_leave_no_overlay() {
    let Some(session) = desktop() else { return };
    let canvas = canvas(&session);
    for (fault, expected) in [
        (Fault::Capture, Fail::Capture),
        (Fault::Window, Fail::Overlay),
        (Fault::Focus, Fail::Overlay),
        (Fault::Panic, Fail::Overlay),
    ] {
        probe::inject(fault);
        let run = start();
        // The panic comes after Ready.
        if fault == Fault::Panic {
            assert!(matches!(run.next().0, PickEvent::Ready { .. }));
        }
        let event = run.ended();
        assert!(
            matches!(event, PickEvent::Failed(f) if f == expected),
            "{fault:?}: {event:?}"
        );
        assert!(wait_until(|| in_front(canvas.id())), "{fault:?}");
    }
}

#[test]
#[ignore = "uses the desktop"]
fn a_panicking_receiver_releases_everything() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let (sender, events) = std::sync::mpsc::channel();
    let pick = tt_win::screen_pick::Pick::start(move |event| {
        let moved = matches!(event, PickEvent::Moved { .. });
        let _ = sender.send(event);
        assert!(!moved, "injected receiver panic");
    })
    .expect("pick");
    let last = std::iter::from_fn(|| events.recv_timeout(WAIT).ok()).last();
    assert!(
        matches!(last, Some(PickEvent::Failed(Fail::Overlay))),
        "{last:?}"
    );
    assert!(probe::overlays().is_empty());
    drop(pick);
}

#[test]
#[ignore = "uses the desktop"]
fn dropping_is_bounded_even_when_the_previous_window_is_on_the_dropping_thread() {
    let Some(session) = desktop() else { return };
    let own = OwnWindow::open().expect("own window");
    assert!(own.focus());
    let run = start();
    run.ready();
    let started = Instant::now();
    drop(run.pick);
    assert!(started.elapsed() < Duration::from_secs(2));
    assert!(probe::overlays().is_empty());
    let last = std::iter::from_fn(|| run.events.recv_timeout(WAIT).ok()).last();
    assert!(
        matches!(last, Some((PickEvent::Cancelled(Cancel::Asked), 0))),
        "{last:?}"
    );
    drop(session);
}

#[test]
#[ignore = "uses the desktop"]
fn quick_starts_and_drops_leak_nothing() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    // The first picking loads what the process keeps.
    let run = start();
    run.ready();
    drop(run);
    let objects = probe::gui_objects();
    let threads = probe::threads();
    for round in 0..30u64 {
        let run = start();
        // At once, during the capture, around the windows, after Ready.
        std::thread::sleep(Duration::from_millis(round % 6 * 15));
        drop(run.pick);
        let last = std::iter::from_fn(|| run.events.recv_timeout(WAIT).ok()).last();
        assert!(
            matches!(last, Some((PickEvent::Cancelled(_), 0))),
            "round {round}: {last:?}"
        );
        assert!(probe::overlays().is_empty());
    }
    assert!(
        wait_until(|| probe::threads() <= threads),
        "threads {threads} -> {}",
        probe::threads()
    );
    let after = probe::gui_objects();
    println!("gdi, user before {objects:?} after {after:?}");
    assert!(after.0 <= objects.0 + 2 && after.1 <= objects.1 + 2);
}

#[test]
#[ignore = "uses the desktop"]
fn start_time_and_memory() {
    let Some(session) = desktop() else { return };
    let _canvas = canvas(&session);
    let monitors = tt_win::monitors::displays().expect("monitors");
    for monitor in &monitors {
        println!("monitor {:?}", monitor.monitor.bounds);
    }
    for round in 0..5 {
        let before = probe::memory();
        let started = Instant::now();
        let run = start();
        assert!(matches!(run.next().0, PickEvent::Ready { .. }));
        let ready = started.elapsed();
        let during = probe::memory();
        run.pick.cancel();
        run.ended();
        let after = probe::memory();
        println!(
            "round {round}: ready {ready:?}; private/working MB before {:?} during {:?} after {:?}",
            megabytes(before),
            megabytes(during),
            megabytes(after)
        );
    }
}

fn megabytes((private, working): (usize, usize)) -> (usize, usize) {
    (private >> 20, working >> 20)
}
