use slint::winit_030::winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey, SmolStr};
use tt_core::Modifiers;
use tt_core::switcher::{Event, Open};

use super::*;

const ALT: Modifiers = Modifiers::ALT;

fn context(searching: bool, held: Modifiers) -> Context {
    Context {
        searching,
        composing: false,
        held,
        right_alt: false,
        chord: "Alt+`".parse().expect("a hotkey"),
    }
}

fn stroke(key: Key, code: KeyCode) -> Stroke {
    Stroke {
        pressed: true,
        repeat: false,
        synthetic: false,
        key,
        physical: PhysicalKey::Code(code),
    }
}

fn typed(text: &str, code: KeyCode) -> Stroke {
    stroke(Key::Character(SmolStr::new(text)), code)
}

#[test]
fn a_synthetic_event_is_swallowed() {
    let mut key = stroke(Key::Named(NamedKey::Escape), KeyCode::Escape);
    key.synthetic = true;
    let meaning = interpret(&key, context(false, ALT));
    assert!(meaning.consumed && meaning.event.is_none());
}

#[test]
fn only_releases_of_the_hotkeys_modifiers_count() {
    for (named, counts) in [
        (NamedKey::Alt, true),
        (NamedKey::Shift, false),
        (NamedKey::Super, false),
    ] {
        let mut key = stroke(Key::Named(named), KeyCode::AltLeft);
        key.pressed = false;
        let meaning = interpret(&key, context(false, Modifiers::NONE));
        assert_eq!(meaning.event.is_some(), counts, "{named:?}");
    }
}

#[test]
fn a_chord_with_ctrl_does_not_pin_on_left_ctrl() {
    let mut with_ctrl = context(false, ALT | Modifiers::CTRL);
    with_ctrl.chord = "Ctrl+Alt+F8".parse().expect("a hotkey");
    let key = stroke(Key::Named(NamedKey::Control), KeyCode::ControlLeft);
    assert!(interpret(&key, with_ctrl).event.is_none());
}

#[test]
fn a_repeat_of_left_ctrl_does_not_pin() {
    let mut key = stroke(Key::Named(NamedKey::Control), KeyCode::ControlLeft);
    key.repeat = true;
    assert!(interpret(&key, context(false, ALT)).event.is_none());
}

#[test]
fn digits_switch_while_holding_and_with_alt_in_search() {
    let key = typed("2", KeyCode::Digit2);
    let digit = |searching, held| interpret(&key, context(searching, held)).event;
    assert!(matches!(
        digit(false, ALT),
        Some(Event::Digit {
            digit: 2,
            alt: true
        })
    ));
    assert!(matches!(
        digit(true, ALT),
        Some(Event::Digit {
            digit: 2,
            alt: true
        })
    ));
    let plain = interpret(&key, context(true, Modifiers::NONE));
    assert!(!plain.consumed && plain.event.is_none());
}

#[test]
fn altgr_types_into_the_field_instead() {
    let mut altgr = context(true, ALT | Modifiers::CTRL);
    altgr.right_alt = true;
    let meaning = interpret(&typed("a", KeyCode::KeyA), altgr);
    assert!(!meaning.consumed && meaning.event.is_none());
}

#[test]
fn the_chord_key_with_shift_moves_back_when_it_gets_here() {
    let key = typed("`", KeyCode::Backquote);
    let back = interpret(&key, context(false, ALT | Modifiers::SHIFT));
    assert!(matches!(back.event, Some(Event::Hotkey(Open::Backward))));
    assert!(interpret(&key, context(false, ALT)).event.is_none());
    // without the modifiers it is typed like any other character
    assert!(!interpret(&key, context(true, Modifiers::NONE)).consumed);
}

#[test]
fn tab_moves_only_in_search_and_punctuation_does_not_start_it() {
    let tab = stroke(Key::Named(NamedKey::Tab), KeyCode::Tab);
    assert!(interpret(&tab, context(false, ALT)).event.is_none());
    assert!(matches!(
        interpret(&tab, context(true, ALT | Modifiers::SHIFT)).event,
        Some(Event::Tab { back: true })
    ));
    assert!(
        interpret(&typed("-", KeyCode::Minus), context(false, ALT))
            .event
            .is_none()
    );
}
