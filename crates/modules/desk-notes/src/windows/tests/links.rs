//! Links by keyboard.

use slint::platform::Key;

use super::{Note, open, view};
use crate::windows::NoteEvent;
use crate::windows::ui::NoteState;

/// Pin, Colour, Roll up, More and Close come before the text.
const STRIP: usize = 5;

fn tab_to(note: &Note, stop: usize) {
    for _ in 0..STRIP + stop {
        note.press(Key::Tab);
    }
}

fn label(note: &Note) -> String {
    let link = note.find("note-link");
    link.accessible_label().unwrap_or_default().into()
}

fn opened(url: &str) -> NoteEvent {
    NoteEvent::OpenLink(url.to_owned())
}

#[test]
fn a_line_with_links_is_a_stop_where_arrows_choose_and_enter_opens() {
    let note = open(view("xem [một](https://a.vn) và https://b.vn nhé"));
    tab_to(&note, 1);
    assert_eq!(label(&note), "Link 1 of 2: một, https://a.vn");
    note.press(Key::Return);
    assert!(note.events() == [opened("https://a.vn")]);
    note.press(Key::RightArrow);
    assert_eq!(label(&note), "Link 2 of 2: https://b.vn");
    note.press(Key::Return);
    assert!(note.events() == [opened("https://b.vn")]);
    note.press(Key::RightArrow);
    assert_eq!(label(&note), "Link 1 of 2: một, https://a.vn");
    note.press(Key::LeftArrow);
    note.press(Key::Return);
    assert!(note.events() == [opened("https://b.vn")]);
}

#[test]
fn a_checkbox_line_keeps_space_for_the_box_and_the_link_comes_after_it() {
    let note = open(view("- [ ] đọc https://a.vn"));
    tab_to(&note, 1);
    note.press(" ");
    assert_eq!(note.changed().as_deref(), Some("- [x] đọc https://a.vn"));
    note.press(Key::Tab);
    note.press(" ");
    assert!(note.events().is_empty());
    note.press(Key::Return);
    assert!(note.events() == [opened("https://a.vn")]);
}

#[test]
fn lines_without_an_allowed_link_have_no_stop_and_enter_edits() {
    let note = open(view("chữ [tệp](file:///c:/a) thường"));
    assert!(!note.has("note-link"));
    note.press(Key::Return);
    assert_eq!(note.window.inner.ui.get_state(), NoteState::Editing);
}
