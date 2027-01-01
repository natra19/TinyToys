//! The overlay window and the foreground watcher, on a hidden desktop of their own.
//!
//! `cargo test -p tt-win --features test-support --test overlay_window`

#![cfg(feature = "test-support")]

use std::sync::mpsc;
use std::time::Duration;

use tt_win::overlay_window::{OverlayStyle, WatchEvent, Watcher, facts_of, live_hooks};
use tt_win::test_support::{
    ProbeWindow, active_window, layered_alpha, on_hidden_desktop, pump_until, window_at,
    window_styles, write_bare_styles,
};
use tt_win::window_style::{Point, Rect, window_rect};

const UNDER: Rect = Rect {
    x: 0,
    y: 0,
    width: 600,
    height: 400,
};
const PANEL: Rect = Rect {
    x: 12,
    y: 12,
    width: 220,
    height: 32,
};
const INSIDE: Point = Point { x: 40, y: 20 };

fn assert_overlay(window: isize, alpha: u8) {
    let styles = window_styles(window);
    assert!(
        styles.transparent && styles.layered && styles.no_activate && styles.tool && !styles.app,
        "{styles:?}"
    );
    assert_eq!(layered_alpha(window), Some(alpha));
}

#[test]
fn an_overlay_lets_clicks_through_and_keeps_its_styles() {
    if !on_hidden_desktop("an_overlay_lets_clicks_through_and_keeps_its_styles") {
        return;
    }
    let under = ProbeWindow::open(UNDER).expect("window below");
    let panel = ProbeWindow::open(PANEL).expect("panel");
    assert_eq!(window_at(INSIDE), panel.id());
    let active = active_window();

    let style = OverlayStyle::apply(panel.id(), 85, false).expect("style");

    assert_overlay(panel.id(), 217);
    assert!(window_styles(panel.id()).topmost);
    assert_eq!(window_at(INSIDE), under.id(), "a click must go through");
    assert_eq!(active_window(), active);
    write_bare_styles(panel.id());
    assert_overlay(panel.id(), 217);
    style.set_opacity(70).expect("opacity");
    assert_overlay(panel.id(), 179);
    style.place(Point { x: 300, y: 200 }).expect("place");
    let rect = window_rect(panel.id()).expect("rect");
    assert_eq!(
        (rect.x, rect.y, rect.width, rect.height),
        (300, 200, 220, 32)
    );
    style.raise().expect("raise");
    assert_eq!(active_window(), active);

    drop(style);
    write_bare_styles(panel.id());
    assert!(
        !window_styles(panel.id()).transparent,
        "the subclass is gone"
    );
}

#[test]
fn the_style_survives_the_window_going_first() {
    if !on_hidden_desktop("the_style_survives_the_window_going_first") {
        return;
    }
    let panel = ProbeWindow::open(PANEL).expect("panel");
    let style = OverlayStyle::apply(panel.id(), 100, false).expect("style");
    drop(panel);
    assert!(style.raise().is_err());
    drop(style);
}

#[test]
fn facts_of_no_window_a_small_one_and_a_full_screen_one() {
    if !on_hidden_desktop("facts_of_no_window_a_small_one_and_a_full_screen_one") {
        return;
    }
    let none = facts_of(0);
    assert!(none.shell && !none.covers_monitor && none.monitor.is_none());

    let small = ProbeWindow::open(UNDER).expect("window");
    let facts = facts_of(small.id());
    assert!(!facts.shell && facts.own && !facts.covers_monitor);
    let bounds = facts.monitor.expect("a monitor").bounds;

    let full = ProbeWindow::open(bounds).expect("window");
    assert!(facts_of(full.id()).covers_monitor);
}

#[test]
fn a_watcher_reports_at_start_and_leaves_nothing() {
    if !on_hidden_desktop("a_watcher_reports_at_start_and_leaves_nothing") {
        return;
    }
    for _ in 0..3 {
        let (send, events) = mpsc::channel();
        let watcher = Watcher::start(move |event| {
            let _ = send.send(event);
        })
        .expect("watcher");
        let first = events
            .recv_timeout(Duration::from_secs(2))
            .expect("a report");
        assert!(matches!(first, WatchEvent::Foreground(_)));
        assert!(live_hooks() >= 1);
        drop(watcher);
        assert_eq!(live_hooks(), 0);
        // the sender went with the thread
        assert!(pump_until(Duration::from_secs(2), || matches!(
            events.try_recv(),
            Err(mpsc::TryRecvError::Disconnected)
        )));
    }
}
