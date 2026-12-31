//! A note at its size limit, and text an input method is still composing.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};
use tt_core::notes::MAX_NOTE_BYTES;

use super::{Note, open, view};
use crate::windows::NoteEvent;

/// A note of exactly the limit, open in the editor.
fn full() -> (Note, String) {
    let line = "a".repeat(126) + "\r\n";
    let text = line.repeat(MAX_NOTE_BYTES / line.len());
    assert_eq!(text.len(), MAX_NOTE_BYTES);
    let mut start = view(&text);
    start.editing = true;
    let note = open(start);
    note.events();
    (note, text)
}

fn hold(note: &Note, key: SharedString, repeats: usize) {
    let window = note.window.inner.ui.window();
    window.dispatch_event(WindowEvent::KeyPressed { text: key.clone() });
    for _ in 0..repeats {
        window.dispatch_event(WindowEvent::KeyPressRepeated { text: key.clone() });
    }
    window.dispatch_event(WindowEvent::KeyReleased { text: key });
}

#[test]
fn a_full_note_refuses_typing_and_formatting_and_says_so_once_per_attempt() {
    let (note, text) = full();
    hold(&note, "x".into(), 3);
    assert!(note.events() == [NoteEvent::TooLarge], "a held key");
    note.press("x");
    assert!(note.events() == [NoteEvent::TooLarge], "the next press");
    hold(&note, Key::Return.into(), 2);
    assert!(note.events() == [NoteEvent::TooLarge], "Enter");
    note.chord(false, "b");
    assert!(note.events() == [NoteEvent::TooLarge], "Ctrl+B");
    note.click("note-format-checklist");
    assert!(note.events() == [NoteEvent::TooLarge], "a button");
    assert!(note.window.text() == text);
    assert!(note.window.inner.ui.get_source() == text.as_str());
}

#[test]
fn a_paste_into_a_full_note_is_refused_and_changes_nothing() {
    let (note, text) = full();
    assert!(note.window.insert_text("x").is_err());
    assert!(note.events().is_empty());
    assert!(note.window.text() == text);
}

#[test]
fn the_text_includes_what_is_being_composed() {
    let mut start = view("ti ng");
    start.editing = true;
    let note = open(start);
    note.press(Key::LeftArrow);
    note.press(Key::LeftArrow);
    note.press(Key::LeftArrow);
    note.window.inner.composing.borrow_mut().push('ế');
    assert_eq!(note.window.text(), "tiế ng");
    note.press(Key::Escape);
    assert_eq!(note.window.text(), "ti ng");
}

#[test]
fn no_combination_with_v_or_insert_reaches_the_text_fields_own_paste() {
    let mut start = view("secret");
    start.editing = true;
    let note = open(start);
    let window = note.window.inner.ui.window();
    let down = |text: SharedString| window.dispatch_event(WindowEvent::KeyPressed { text });
    let up = |text: SharedString| window.dispatch_event(WindowEvent::KeyReleased { text });
    // the clipboard now holds what a paste would bring
    note.chord(false, "a");
    note.chord(false, "c");
    let modifiers = [Key::Control, Key::Shift, Key::Alt, Key::Meta];
    let keys: [SharedString; 3] = ["v".into(), "V".into(), Key::Insert.into()];
    for held in 0..1u8 << modifiers.len() {
        let held = modifiers
            .iter()
            .enumerate()
            .filter(|(at, _)| held & (1 << at) != 0)
            .map(|(_, key)| SharedString::from(*key));
        for key in &keys {
            note.window.set_text("secret");
            held.clone().for_each(down);
            down(key.clone());
            up(key.clone());
            held.clone().for_each(up);
            let text = note.window.inner.ui.get_source();
            let names: Vec<_> = held.clone().collect();
            assert!(
                text.matches("secret").count() <= 1,
                "{names:?} {key:?}: {text}"
            );
        }
    }
}
