//! The body editor's keys as the window answers them.

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{LogicalPosition, SharedString};

use super::render_tests::Screen;
use crate::module::tests::Setup;
use crate::ui::TypingEdit;

fn key(setup: &Setup, text: &str, at: i32, name: &str) -> TypingEdit {
    setup.data(|d| d.invoke_typing("body".into(), text.into(), at, at, name.into()))
}

#[test]
fn the_help_answers_a_key_and_undo_takes_it_back() {
    let setup = Setup::opened();
    setup.edit("url", "http://a.test/");
    setup.act("method", 1);
    setup.act("body-kind", 1);

    let answer = key(&setup, "", 0, "{");
    assert!(answer.handled);
    assert_eq!((answer.text.as_str(), answer.caret), ("{}", 1));
    let answer = key(&setup, "{}", 1, "return");
    assert_eq!((answer.text.as_str(), answer.caret), ("{\n  \n}", 4));
    // an ordinary letter is left to the field
    assert!(!key(&setup, "{\n  \n}", 4, "a").handled);

    let back = key(&setup, "{\n  \n}", 4, "undo");
    assert_eq!(back.text, "{}");
    let back = key(&setup, "{}", 1, "undo");
    assert_eq!(back.text, "");
    let again = key(&setup, "", 0, "redo");
    assert_eq!(again.text, "{}");
}

/// Real key events into the focused editor of the headless window.
#[test]
fn keys_in_the_editor_get_the_help_and_undo() {
    let screen = Screen::new(false);
    screen.act("method", 1);
    screen.act("section", 2);
    screen.act("body-kind", 1);
    let position = LogicalPosition::new(600.0, 300.0);
    let button = PointerEventButton::Left;
    for event in [
        WindowEvent::PointerPressed { position, button },
        WindowEvent::PointerReleased { position, button },
    ] {
        screen.screen.dispatch_event(event);
    }
    let press = |text: SharedString| {
        let pressed = WindowEvent::KeyPressed { text: text.clone() };
        screen.screen.dispatch_event(pressed);
        screen
            .screen
            .dispatch_event(WindowEvent::KeyReleased { text });
        screen.settle();
    };
    let body = || screen.setup.data(|d| d.get_body_text()).to_string();

    press("{".into());
    assert_eq!(body(), "{}");
    press(Key::Return.into());
    press("\"".into());
    press("a".into());
    press("\"".into());
    assert_eq!(body(), "{\n  \"a\"\n}");
    press(Key::Tab.into());
    assert_eq!(body(), "{\n  \"a\"  \n}");
    let control: SharedString = Key::Control.into();
    screen.screen.dispatch_event(WindowEvent::KeyPressed {
        text: control.clone(),
    });
    press("z".into());
    assert_eq!(body(), "{\n  \"a\"\n}");
    press("y".into());
    assert_eq!(body(), "{\n  \"a\"  \n}");
}
