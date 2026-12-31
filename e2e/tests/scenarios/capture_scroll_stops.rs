//! SC-E11 and SC-E12: what stops or pauses `Scroll for me`, and that nothing is sent to the
//! page afterwards. A hung page ends as a finished picture on the clipboard, and so does a
//! stop that does not work, so both follow the history rules.
//!
//! The test windows are declared before the app: a failing test ends the app first, so that
//! it never scrolls what is behind them.

use std::thread;
use std::time::{Duration, Instant};

use e2e::{App, Desk, TIMEOUT, wait_until, windows_titled};
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::screen_pick::probe::Canvas;
use tt_win::test_support::HeldKeys;
use tt_win::window_style::{Point, Rect};

use crate::capture_scroll::{begin, panel_key};
use crate::capture_scroll_window::*;
use crate::capture_support::*;
use crate::color_picker_support::{assert_no_modifier, keep_clipboard};
use crate::common::VK_ESCAPE;
use crate::history::history_allowed;

/// Long enough that automatic scrolling cannot reach the end before the test stops it.
const LONG: i32 = 6000;
/// Longer than the pause between two wheel turns.
const QUIET: Duration = Duration::from_millis(1500);
const PANEL: &str = "TinyToys screen capture";

/// What the panel says now; empty without a panel. It does not wait, so that a caller's wait
/// stays in charge.
fn message(app: &App) -> String {
    windows_titled(app.pid(), PANEL)
        .iter()
        .find_map(|w| w.try_element("cap-scroll-message"))
        .map(|element| element.name())
        .unwrap_or_default()
}

#[track_caller]
fn wait_message(app: &App, parts: &[&str]) {
    let asked = Instant::now();
    loop {
        let said = message(app);
        if parts.iter().any(|part| said.contains(part)) {
            return;
        }
        assert!(
            asked.elapsed() < TIMEOUT,
            "the panel says {said:?}, not one of {parts:?}"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Nothing more reaches the page.
#[track_caller]
fn assert_quiet(page: &Page) {
    let sent = page.wheels();
    // the time is what is tested
    thread::sleep(QUIET);
    assert_eq!(page.wheels(), sent, "a wheel turn after the stop");
}

/// A scrolling capture of the page, scrolling by itself and under way.
#[track_caller]
fn scrolling(desk: &Desk, app: &App, page: &Page) {
    page.jump(0);
    begin(desk, app, page);
    let sent = page.wheels();
    panel_key(desk, app, u16::from(b'A'));
    wait_until("two wheel turns", || page.wheels() >= sent + 2);
}

/// `Esc`, and `D` where it asks, until nothing of the capture is left.
#[track_caller]
fn discard(desk: &Desk, app: &App) {
    let panel = chrome_with(app, "cap-scroll-message");
    panel.activate(desk);
    panel.press(desk, Modifiers::NONE, VK_ESCAPE);
    let asked = || {
        e2e::windows_of(app.pid())
            .iter()
            .any(|w| w.try_element("cap-discard").is_some())
    };
    wait_until("the question or the end", || {
        asked() || overlays(app).is_empty() && !e2e::has_window(app.pid(), PANEL)
    });
    if asked() {
        panel_key(desk, app, u16::from(b'D'));
    }
    wait_gone(app);
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e11_automatic_scrolling_stops() {
    let Some(desk) = Desk::acquire("SC-E11") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let page = Page::open_with(LONG);
    let app = launch("SC-E11");
    let sequence = tt_win::clipboard::sequence_number();

    // the pointer moves, staying on the page, so that a turn sent after all is counted
    scrolling(&desk, &app, &page);
    point_at(&desk, page.at(WIDTH / 2 + 40, (HEADER + VIEW) / 2 + 40));
    wait_message(&app, &["The mouse moved, so scrolling stopped."]);
    assert_quiet(&page);
    discard(&desk, &app);

    // Ctrl held pauses it, released it goes on, Esc stops it
    scrolling(&desk, &app, &page);
    let front = Target::foreground().expect("the panel in front");
    assert_eq!(front.pid(), app.pid(), "the panel lost the keyboard");
    let held = HeldKeys::press(&desk.session, &front, Modifiers::CTRL).expect("Ctrl");
    wait_message(&app, &["Paused while a key is held."]);
    assert_quiet(&page);
    let sent = page.wheels();
    drop(held);
    wait_until("the scrolling to go on", || page.wheels() > sent);
    panel_key(&desk, &app, VK_ESCAPE);
    wait_message(&app, &["Scroll the page yourself"]);
    assert_quiet(&page);
    discard(&desk, &app);

    // another window takes the keyboard, the page staying uncovered under the pointer
    let origin = page.at(0, 0);
    let beside = Rect {
        x: origin.x,
        y: origin.y - 140,
        width: 160,
        height: 120,
    };
    scrolling(&desk, &app, &page);
    let other = Canvas::open(beside, &[]).expect("a second test window");
    let target = Target::from_window(other.id()).expect("test window");
    wait_until("the other window in front", || target.activate());
    wait_message(&app, &["Another window took the keyboard"]);
    assert_quiet(&page);
    discard(&desk, &app);
    drop(other);

    // a window covers the place the wheel is sent to, without taking the keyboard
    scrolling(&desk, &app, &page);
    let middle = page.at(WIDTH / 2, (HEADER + VIEW) / 2);
    let cover = Cover::open(Point {
        x: middle.x - 60,
        y: middle.y - 40,
    });
    wait_message(&app, &["Another window covers the page"]);
    let covered = cover.wheels();
    assert_quiet(&page);
    assert_eq!(cover.wheels(), covered, "a wheel turn on the cover");
    drop(cover);
    discard(&desk, &app);

    assert_eq!(tt_win::clipboard::sequence_number(), sequence);
    assert_log_private(&app);
    assert_no_modifier();
}

/// A page that stops answering shows no new rows, and the app ends automatic scrolling after
/// three such steps: it takes the standing page for its end and finishes the picture.
#[test]
#[ignore = "uses the real desktop"]
fn sc_e12_hung_page() {
    let Some(desk) = Desk::acquire("SC-E12") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let page = Page::open_with(LONG);
    let app = launch("SC-E12");
    let sequence = tt_win::clipboard::sequence_number();

    scrolling(&desk, &app, &page);
    // the page sleeps from the moment it takes the command
    let hung = Instant::now();
    page.hang();
    wait_until("the app to end the scrolling of the hung page", || {
        let said = message(&app);
        assert!(
            !said.contains("stopped") && !said.contains("doesn\u{2019}t scroll"),
            "stopped instead of finishing: {said}"
        );
        tt_win::clipboard::sequence_number() != sequence
    });
    // the app answers: its card is up and the panel is gone
    chrome_with(&app, "cap-card");
    wait_gone(&app);
    assert!(
        hung.elapsed() < HANG,
        "only done once the page answered again"
    );
    // turns sent while it slept arrive when it wakes; after that, none
    thread::sleep(HANG);
    assert_quiet(&page);
    assert_log_private(&app);
    assert_no_modifier();
}
