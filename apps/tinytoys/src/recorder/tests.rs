use slint::winit_030::winit::keyboard::{
    Key as Logical, KeyCode, ModifiersState, NamedKey, PhysicalKey,
};
use tt_core::Modifiers;

use super::{Held, key_of};

fn name(logical: Logical, code: KeyCode) -> Option<&'static str> {
    key_of(&logical, PhysicalKey::Code(code)).map(tt_core::Key::name)
}

#[test]
fn follows_the_layout_for_latin_keys() {
    // AZERTY: the key at the QWERTY "Q" position types "a"
    assert_eq!(
        name(Logical::Character("a".into()), KeyCode::KeyQ),
        Some("A")
    );
    assert_eq!(
        name(Logical::Character(";".into()), KeyCode::Semicolon),
        Some(";")
    );
}

#[test]
fn uses_the_position_for_other_alphabets() {
    assert_eq!(
        name(Logical::Character("м".into()), KeyCode::KeyV),
        Some("V")
    );
}

#[test]
fn maps_named_keys_and_ignores_modifiers() {
    let left = name(Logical::Named(NamedKey::ArrowLeft), KeyCode::ArrowLeft);
    assert_eq!(left, Some("Left"));
    assert_eq!(
        name(Logical::Named(NamedKey::F12), KeyCode::F12),
        Some("F12")
    );
    assert_eq!(
        name(Logical::Named(NamedKey::Control), KeyCode::ControlLeft),
        None
    );
    assert_eq!(
        name(Logical::Named(NamedKey::Super), KeyCode::SuperLeft),
        None
    );
}

/// The test's own keyboard has nothing down: only the events say what was held.
#[test]
fn modifiers_come_from_the_events() {
    let mut held = Held::default();
    held.changed(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SHIFT);
    assert_eq!(
        held.modifiers(),
        Modifiers::CTRL | Modifiers::ALT | Modifiers::SHIFT
    );
    held.changed(ModifiersState::SUPER);
    assert_eq!(held.modifiers(), Modifiers::WIN);
    held.changed(ModifiersState::empty());
    assert_eq!(held.modifiers(), Modifiers::NONE);
}

#[test]
fn alt_gr_is_ctrl_alt() {
    let alt_graph = Logical::Named(NamedKey::AltGraph);
    let mut held = Held::default();
    held.key(&alt_graph, true);
    // winit reports no Ctrl or Alt meanwhile
    held.changed(ModifiersState::empty());
    held.key(&Logical::Character("e".into()), true);
    assert_eq!(held.modifiers(), Modifiers::CTRL | Modifiers::ALT);
    held.key(&alt_graph, false);
    assert_eq!(held.modifiers(), Modifiers::NONE);
}
