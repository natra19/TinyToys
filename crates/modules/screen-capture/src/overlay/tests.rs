use tt_core::capture::Point;
use tt_win::capture_overlay::{Button, Modifiers, OverlayEvent};

use super::*;

fn down(key: u16) -> OverlayEvent {
    OverlayEvent::KeyDown {
        key,
        repeat: false,
        modifiers: Modifiers::default(),
    }
}

fn up(key: u16) -> OverlayEvent {
    OverlayEvent::KeyUp {
        key,
        modifiers: Modifiers::default(),
    }
}

fn pressed(key: Key) -> Option<Event> {
    Some(Event::Input(Input::Key {
        key,
        shift: false,
        control: false,
    }))
}

#[test]
fn esc_and_enter_act_on_release_and_esc_is_answered_on_press() {
    assert_eq!(translate(down(0x1B)), Some(Event::Answer));
    assert_eq!(translate(up(0x1B)), pressed(Key::Escape));
    assert_eq!(translate(down(0x0D)), None);
    assert_eq!(translate(up(0x0D)), pressed(Key::Enter));
}

#[test]
fn other_keys_act_on_press_only() {
    assert_eq!(translate(down(u16::from(b'2'))), pressed(Key::Char('2')));
    assert_eq!(translate(up(u16::from(b'2'))), None);
    assert_eq!(translate(down(0x25)), pressed(Key::Left));
    assert_eq!(translate(down(0x10)), None, "a modifier alone");
}

#[test]
fn only_the_left_button_counts() {
    let at = Point { x: -4, y: 9 };
    let press = |button| OverlayEvent::Pressed {
        button,
        at,
        clicks: 2,
        modifiers: Modifiers::default(),
    };
    assert_eq!(
        translate(press(Button::Left)),
        Some(Event::Input(Input::Pressed {
            at,
            clicks: 2,
            control: false,
        }))
    );
    assert_eq!(translate(press(Button::Right)), None);
}

#[test]
fn slint_key_texts_mean_the_same_keys() {
    let text = |key: slint::platform::Key| slint::SharedString::from(key);
    assert_eq!(
        Key::from_text(&text(slint::platform::Key::Escape)),
        Some(Key::Escape)
    );
    assert_eq!(
        Key::from_text(&text(slint::platform::Key::Return)),
        Some(Key::Enter)
    );
    assert_eq!(Key::from_text("a"), Some(Key::Char('A')));
    assert_eq!(Key::from_text("\u{13}"), Some(Key::Char('S')), "Ctrl+S");
    assert_eq!(Key::from_text("]"), Some(Key::Char(']')));
    assert_eq!(Key::from_text("ab"), None);
}
