//! What the review found in what the window shows: the live view of a stream and two
//! layouts.

use std::time::Duration;

use i_slint_backend_testing::ElementQuery;
use slint::{ComponentHandle, Model};

use super::fix_tests::{STREAM, start, until};
use crate::jobs::fake::Answer;
use crate::module::tests::Setup;
use crate::ui::{ViewerEvent, ViewerEventKind};

fn rows(setup: &Setup) -> usize {
    setup.data(|d| d.get_view().rows.row_count())
}

#[test]
fn a_silent_stream_does_not_stand_under_another_tabs_response() {
    let setup = Setup::opened();
    let mut silent = Answer::ok(200, STREAM, "");
    silent.stays_open = true;
    setup.edit("url", "http://a.test/events");
    setup.desktop.script.push(silent);
    let thread = start(&setup);
    setup.act("new-tab", 0);
    setup.edit("url", "http://a.test/other");
    let body = Answer::ok(200, &[("Content-Type", "text/plain")], "other tab");
    setup.desktop.script.push(body);
    setup.act("send", 0);
    setup.answer();
    assert!(rows(&setup) > 0);
    setup.act("tab", 0);
    until(&setup, "no live view", || {
        setup.data(|d| d.get_res_state()) == 5
    });
    assert_eq!(rows(&setup), 0);
    setup.act("stop-stream", 0);
    thread.join().expect("the request ends");
}

#[test]
fn a_stream_scrolled_back_stays_until_the_newest_is_asked_for() {
    let setup = Setup::opened();
    let lines: String = (0..200).map(|n| format!("data: {n}\n\n")).collect();
    let mut answer = Answer::ok(200, STREAM, lines);
    answer.stays_open = true;
    setup.edit("url", "http://a.test/events");
    setup.desktop.script.push(answer);
    let thread = start(&setup);
    let scroll = || setup.data(|d| d.get_view().scroll);
    until(&setup, "not at the tail", || {
        rows(&setup) > 300 && scroll() > 0.0
    });
    let watch = setup.window(|w| {
        let inner = w.inner();
        let state = inner.state.borrow();
        match &state.current().response {
            super::state::Response::Waiting(waiting) => waiting.watch.clone(),
            _ => panic!("not streaming"),
        }
    });
    let more = |text: &str| {
        watch.add(text.as_bytes(), 201);
        std::thread::sleep(Duration::from_millis(300));
        setup.window(|w| w.inner().sync());
        setup.settle();
    };
    let held = rows(&setup);
    more("data: a\n\n");
    assert!(rows(&setup) > held, "at the tail it follows");
    assert!(!setup.data(|d| d.get_stream_behind()));

    setup.data(|d| {
        d.invoke_viewer_event(ViewerEvent {
            kind: ViewerEventKind::Scrolled,
            y: 0.0,
            ..ViewerEvent::default()
        })
    });
    let held = rows(&setup);
    more("data: b\n\n");
    assert_eq!(rows(&setup), held, "scrolled back it stays");
    assert!(setup.data(|d| d.get_stream_behind()));
    assert!(setup.find("http-stream-newest").is_some());

    setup.act("stream-newest", 0);
    setup.settle();
    until(&setup, "did not follow again", || rows(&setup) > held);
    setup.act("stop-stream", 0);
    thread.join().expect("the request ends");
    setup.settle();
    assert!(!setup.data(|d| d.get_stream_behind()));
}

#[test]
fn closing_the_window_keeps_the_cookies_a_running_stream_brought() {
    let mut setup = Setup::opened();
    let headers = [STREAM[0], ("Set-Cookie", "sid=1; Max-Age=600")];
    let mut answer = Answer::ok(200, &headers, "data: 1\n\n");
    answer.stays_open = true;
    setup.edit("url", "http://a.test/events");
    setup.desktop.script.push(answer);
    let thread = start(&setup);
    until(&setup, "no live view", || {
        setup.data(|d| d.get_res_state()) == 5
    });
    assert!(!setup.local().join("cookies.bin").exists());
    tt_core::Module::stop(&mut setup.module);
    assert!(setup.local().join("cookies.bin").exists());
    thread.join().expect("the request ends");
}

fn place(setup: &Setup, label: &str) -> (f32, f32, f32, f32) {
    let wanted = label.to_owned();
    let element = ElementQuery::from_root(&setup.ui())
        .match_descendants()
        .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == wanted.as_str()))
        .find_first()
        .unwrap_or_else(|| panic!("no {label}"));
    let (at, size) = (element.absolute_position(), element.size());
    (at.x, at.y, size.width, size.height)
}

#[test]
fn the_captures_headers_stand_over_their_columns() {
    let setup = Setup::opened();
    setup.act("section", 4);
    setup.act("capture-add", 0);
    for width in [800, 1100, 1600] {
        let window = setup.ui();
        window
            .window()
            .set_size(slint::PhysicalSize::new(width, 720));
        setup.settle();
        let (header, field) = (
            place(&setup, "Save as variable"),
            place(&setup, "Variable 1"),
        );
        assert!(
            (header.0 - field.0).abs() < 1.0,
            "{width}: {header:?} {field:?}"
        );
        let (header, field) = (place(&setup, "Kept"), place(&setup, "Kept 1"));
        assert!(
            (header.0 - field.0).abs() < 1.0,
            "{width}: {header:?} {field:?}"
        );
    }
}

#[test]
fn the_cookie_list_takes_the_height_the_response_has() {
    let setup = Setup::opened();
    let window = setup.ui();
    window
        .window()
        .set_size(slint::PhysicalSize::new(1100, 720));
    let headers = [("Set-Cookie", "a=1"), ("Set-Cookie", "b=2")];
    setup.desktop.script.push(Answer::ok(200, &headers, "ok"));
    setup.edit("url", "http://a.test/");
    setup.act("send", 0);
    setup.answer();
    setup.act("res-tab", 2);
    let (pane, button) = (
        place(&setup, "Response"),
        place(&setup, "Clear all cookies"),
    );
    let below = (pane.1 + pane.3) - (button.1 + button.3);
    assert!(below <= 12.0, "{below} px empty: {pane:?} {button:?}");
}
