//! SC-E05 manual, SC-E06 automatic and SC-E07 lost match of a scrolling capture.
//!
//! The finished picture is a normal clipboard entry, so these follow the history rules.

use e2e::{App, Desk, TIMEOUT, wait_until};
use tt_win::focus::Target;
use tt_win::input::{Modifiers, wait_modifiers_released};
use tt_win::screen_pick::probe::wheel;
use tt_win::test_support::chord;

use crate::capture_scroll_window::*;
use crate::capture_support::*;
use crate::color_picker_support::{assert_no_modifier, keep_clipboard};
use crate::common::{CHORD, VK_ENTER, VK_ESCAPE};
use crate::history::history_allowed;

const WHOLE: (u32, u32) = (WIDTH as u32, (HEADER + DOCUMENT) as u32);

/// Scrolling mode picked, the whole test window dragged, the panel up.
#[track_caller]
pub fn begin(desk: &Desk, app: &App, page: &Page) {
    page.front(desk);
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    chord(&desk.session, &page.target(), CHORD, CAPTURE_KEY).expect("hotkey");
    wait_overlay(app);
    key(desk, app, Modifiers::NONE, u16::from(b'S'));
    drag(
        desk,
        app,
        page.at(0, 0),
        page.at(WIDTH - 1, HEADER + VIEW - 1),
    );
    chrome_with(app, "cap-scroll-done");
    wait_until("the panel to have the keyboard", || {
        Target::foreground().is_some_and(|front| front.pid() == app.pid())
    });
}

#[track_caller]
pub fn panel_key(desk: &Desk, app: &App, virtual_key: u16) {
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    let front = Target::foreground().expect("a window in front");
    assert_eq!(front.pid(), app.pid(), "the panel lost the keyboard");
    chord(&desk.session, &front, Modifiers::NONE, virtual_key).expect("key");
}

pub fn text_of(app: &App, id: &str) -> String {
    chrome_with(app, id).element(id).name()
}

/// Turns the wheel over the page until the panel counts `rows`.
#[track_caller]
fn wheel_to(desk: &Desk, app: &App, page: &Page, rows: i32) {
    point_at(desk, page.at(WIDTH / 2, HEADER + VIEW / 2));
    let shown = || {
        let label = text_of(app, "cap-scroll-height");
        let digits: String = label.chars().filter(char::is_ascii_digit).collect();
        digits.parse::<i32>().unwrap_or(0)
    };
    while shown() < rows {
        let before = shown();
        desk.session.check_user_idle().expect("nobody else at work");
        wheel(-60);
        wait_until("the new rows to be joined", || shown() > before);
    }
}

#[track_caller]
fn assert_exact_picture(sequence: u32) {
    wait_until("the picture on the clipboard", || {
        tt_win::clipboard::sequence_number() != sequence
    });
    let content = tt_win::clipboard::read(TIMEOUT).expect("clipboard");
    let dib = content.image.and_then(|image| image.dib).expect("a bitmap");
    let (width, height, pixels) = dib_pixels(&dib);
    assert_eq!((width, height), WHOLE);
    let wrong = pixels
        .iter()
        .enumerate()
        .find(|&(at, &pixel)| pixel != expected(at % width as usize, at / width as usize));
    assert_eq!(wrong, None, "the first wrong pixel");
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e05_scroll_by_hand() {
    let Some(desk) = Desk::acquire("SC-E05") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let page = Page::open();
    let app = launch("SC-E05");
    let sequence = tt_win::clipboard::sequence_number();

    begin(&desk, &app, &page);
    wheel_to(&desk, &app, &page, HEADER + DOCUMENT);
    panel_key(&desk, &app, VK_ENTER);
    assert_exact_picture(sequence);
    chrome_with(&app, "cap-card");
    // the frame goes with the capture
    wait_gone(&app);
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e06_scroll_for_me() {
    let Some(desk) = Desk::acquire("SC-E06") else {
        return;
    };
    if !history_allowed(&desk) {
        return;
    }
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let page = Page::open();
    let app = launch("SC-E06");
    let sequence = tt_win::clipboard::sequence_number();

    begin(&desk, &app, &page);
    panel_key(&desk, &app, u16::from(b'A'));
    // it stops by itself at the end of the page
    assert_exact_picture(sequence);
    chrome_with(&app, "cap-card");
    // the frame goes with the capture
    wait_gone(&app);
    assert_log_private(&app);
    assert_no_modifier();
}

#[test]
#[ignore = "uses the real desktop"]
fn sc_e07_lost_match() {
    let Some(desk) = Desk::acquire("SC-E07") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let page = Page::open();
    let app = launch("SC-E07");
    let sequence = tt_win::clipboard::sequence_number();

    begin(&desk, &app, &page);
    wheel_to(&desk, &app, &page, HEADER + VIEW + 120);
    page.jump(1100);
    wait_until("the lost match to be said", || {
        text_of(&app, "cap-scroll-message").starts_with("Match lost.")
    });
    // back to rows that were seen
    page.jump(120);
    wait_until("the capture to go on", || {
        !text_of(&app, "cap-scroll-message").starts_with("Match lost.")
    });

    // more than a screen: asked first, then nothing is left and nothing was copied
    panel_key(&desk, &app, VK_ESCAPE);
    chrome_with(&app, "cap-discard");
    panel_key(&desk, &app, u16::from(b'D'));
    wait_gone(&app);
    assert_eq!(tt_win::clipboard::sequence_number(), sequence);
    assert_log_private(&app);
    assert_no_modifier();
}
