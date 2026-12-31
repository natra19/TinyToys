//! What the interface audit asked of the request and its response: hidden cookie input, a miss
//! that keeps a value, `F6` with a dialog, and the pictures of the changed states.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

use super::desktop::{Clip, Reply};
use super::render_tests::Screen;
use crate::jobs::fake::Answer;
use crate::jobs::timeline::Trace;
use crate::ui::CookieData;
use tt_win::http::{HttpErrorKind, Phase};

const PASTED: &str = "Cookie: session=VALUE-ONE; theme=VALUE-TWO";

fn press(screen: &Screen, text: SharedString) {
    let pressed = WindowEvent::KeyPressed { text: text.clone() };
    screen.screen.dispatch_event(pressed);
    screen
        .screen
        .dispatch_event(WindowEvent::KeyReleased { text });
}

/// Ctrl+V, answered with `text`, without a frame drawn in between.
fn paste(screen: &Screen, text: &str) {
    let control: SharedString = Key::Control.into();
    let held = WindowEvent::KeyPressed {
        text: control.clone(),
    };
    screen.screen.dispatch_event(held);
    press(screen, "v".into());
    screen
        .screen
        .dispatch_event(WindowEvent::KeyReleased { text: control });
    let token = screen.setup.desktop.reads.borrow_mut().pop();
    let token = token.expect("the clipboard is asked for");
    let reply = Reply::Clipboard {
        token,
        clip: Clip::Text(text.to_owned()),
    };
    screen
        .setup
        .desktop
        .replies
        .lock()
        .expect("replies")
        .push(reply);
}

fn cookie_data(screen: &Screen) -> (bool, String, String) {
    screen.setup.window(|w| {
        let inner = w.inner();
        let data = inner.ui.global::<CookieData<'_>>();
        (
            data.get_paste_shown(),
            data.get_paste_text().into(),
            data.get_paste_count().into(),
        )
    })
}

/// The first frame after a paste, which must not depend on the values.
fn first_frame(value: &str) -> Vec<slint::Rgb8Pixel> {
    std::thread::scope(|scope| {
        let value = value.to_owned();
        scope
            .spawn(move || {
                let screen = Screen::new(false);
                screen.edit("url", "https://api.example.com/v1/books");
                screen.act("section", 6);
                screen.act("cookie-paste", 0);
                paste(&screen, &value);
                screen.setup.deliver();
                screen.one_frame()
            })
            .join()
            .expect("drawn")
    })
}

#[test]
fn a_pasted_cookie_is_never_drawn_or_held_by_the_window() {
    let other = PASTED
        .replace("VALUE-ONE", "another-secret-xyz")
        .replace("VALUE-TWO", "w");
    assert!(
        first_frame(PASTED) == first_frame(&other),
        "a value is drawn"
    );

    let screen = Screen::new(false);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 6);
    screen.act("cookie-paste", 0);
    paste(&screen, PASTED);
    screen.settle();
    let (shown, text, count) = cookie_data(&screen);
    assert!(!shown && text.is_empty(), "{text}");
    assert_eq!(count, "2 cookies detected · values hidden");
    screen.draw("cookies-paste-hidden");
    screen.act("cookie-show", 0);
    assert!(cookie_data(&screen).1.contains("VALUE-ONE"));
    screen.act("cookie-hide", 0);
    assert!(cookie_data(&screen).1.is_empty());
    screen.act("cookie-add", 0);
    screen.draw("cookies-added");
}

#[test]
fn f6_stays_inside_a_dialog() {
    let screen = Screen::new(false);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.act("section", 6);
    screen.act("cookie-paste", 0);
    press(&screen, Key::F6.into());
    screen.settle();
    // the hidden input still has the keyboard
    paste(&screen, PASTED);
    screen.settle();
    assert_eq!(cookie_data(&screen).2, "2 cookies detected · values hidden");
}

fn failed_after_lookup() -> Trace {
    let trace = Trace::default();
    trace.begin("", "GET", "https://test.example.com/v1/books".into());
    trace.phase(Phase::Resolving, 3);
    std::thread::sleep(std::time::Duration::from_millis(12));
    trace.phase(Phase::Connecting, 3);
    std::thread::sleep(std::time::Duration::from_millis(30));
    trace.fail("Could not connect to the server.", false);
    trace
}

#[test]
fn a_failure_names_the_last_measured_step_only() {
    let screen = Screen::new(false);
    screen.edit("url", "https://test.example.com/v1/books");
    screen.act("pane", 1);
    screen.send(Answer::failing(HttpErrorKind::CannotConnect));
    let sentence = || screen.setup.data(|d| d.get_res_sentence()).to_string();
    let phase = || screen.setup.data(|d| d.get_res_phase()).to_string();
    // nothing was measured: the generic text stays
    assert_eq!(sentence(), "Could not connect to the server.");
    screen.setup.window(|w| {
        let inner = w.inner();
        inner.state.borrow_mut().tab().trace = Some(failed_after_lookup());
        inner.sync();
    });
    screen.settle();
    assert_eq!(
        sentence(),
        "Windows found test.example.com but couldn't connect."
    );
    assert!(phase().starts_with("during connect · "), "{}", phase());
}

fn states(dark: bool) {
    let screen = Screen::new(dark);
    screen.edit("url", "https://api.example.com/v1/books");
    screen.draw("idle");
    screen.act("section", 3);
    screen.act("auth-kind", 5);
    screen.draw("idle-oauth");
    // back to no sign-in, or nothing would be sent
    screen.act("auth-kind", 1);
    screen.act("section", 6);
    screen.draw("cookies-empty");
    screen.act("cookie-paste", 0);
    screen.draw("cookies-paste-empty");
    screen.act("cookie-cancel", 0);
    screen.act("section", 4);
    screen.draw("captures-empty");
    screen.act("method", 1);
    screen.act("section", 2);
    screen.act("body-kind", 1);
    screen.edit("body", "{\n  \"name\": \"Lantern\"\n}");
    screen.draw("body-helper");
    screen.send(Answer::ok(
        200,
        &[("Content-Type", "application/json")],
        r#"{"id":"b-204","access_token":"abc"}"#,
    ));
    screen.draw("json");
    assert_eq!(screen.setup.data(|d| d.get_res_state()), 2, "a response");
    screen.act("find", 0);
    screen.draw("json-find");
    screen.act("escape", 0);
    screen.setup.window(|w| {
        w.inner().viewer.reveal(crate::viewer::Side::Left, 1, 0);
    });
    screen.act("use-value", 0);
    screen.draw("save-as-variable");
    screen.act("dialog-cancel", 0);
    screen.act("res-tab", 3);
    screen.draw("sent");
    screen.act("res-tab", 0);
    screen.send(Answer::failing(HttpErrorKind::CannotConnect));
    screen.setup.window(|w| {
        let inner = w.inner();
        inner.state.borrow_mut().tab().trace = Some(failed_after_lookup());
        inner.sync();
    });
    screen.draw("failed");
}

#[test]
fn audit_pictures_light() {
    states(false);
}

#[test]
fn audit_pictures_dark() {
    states(true);
}
