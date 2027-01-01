use slint::platform::{Key, PointerEventButton};
use slint::{ComponentHandle, Model};
use tt_core::notes::NoteColor;

use super::super::popups::Popup;
use super::super::ui::NoteState;
use super::{LIGHT, find, guard, labelled, open, press, settle, view};
use crate::windows::{NoteEvent, NoteWindow};

const LIST: &str = "# Chợ\r\n- [ ] sữa\r\n- [x] trứng\r\ngọi **mẹ**";

#[test]
fn reading_shows_one_line_per_block_and_opens_no_editor() {
    let note = open(view(LIST));
    let ui = &note.window.inner.ui;
    assert_eq!(ui.get_state(), NoteState::Reading);
    assert_eq!(ui.get_lines().row_count(), 4);
    assert!(labelled(ui, "Chợ").is_some());
    assert!(labelled(ui, "gọi mẹ").is_some());
    assert_eq!(ui.get_progress(), "1/2");
    assert!(note.events().is_empty());
}

#[test]
fn a_checkbox_toggles_without_editing_and_can_be_undone() {
    let note = open(view(LIST));
    let boxed = labelled(&note.window.inner.ui, "sữa").expect("the line");
    drop(boxed);
    let check = i_slint_backend_testing::ElementQuery::from_root(&note.window.inner.ui)
        .match_accessible_role(i_slint_backend_testing::AccessibleRole::Checkbox)
        .find_first()
        .expect("a checkbox");
    assert_eq!(check.accessible_checked(), Some(false));
    check.invoke_accessible_default_action();
    let ticked = LIST.replace("- [ ] sữa", "- [x] sữa");
    assert_eq!(note.changed().as_deref(), Some(ticked.as_str()));
    assert_eq!(note.window.inner.ui.get_state(), NoteState::Reading);
    note.chord(false, "z");
    assert_eq!(note.changed().as_deref(), Some(LIST));
    note.chord(false, "y");
    assert_eq!(note.changed(), Some(ticked));
}

#[test]
fn space_toggles_a_focused_checkbox() {
    let note = open(view("- [ ] một"));
    // Pin, Colour, Roll up, More and Close come first, then the box
    for _ in 0..6 {
        note.press(Key::Tab);
    }
    note.press(" ");
    assert_eq!(note.changed().as_deref(), Some("- [x] một"));
}

#[test]
fn a_click_on_a_line_edits_at_its_end() {
    let note = open(view(LIST));
    labelled(&note.window.inner.ui, "sữa")
        .expect("the line")
        .mock_single_click(slint::platform::PointerEventButton::Left);
    settle();
    let ui = &note.window.inner.ui;
    assert_eq!(ui.get_state(), NoteState::Editing);
    let end = LIST.find("sữa").expect("found") + "sữa".len();
    assert_eq!(ui.get_cursor() as usize, end);
    assert_eq!(ui.get_anchor() as usize, end);
    assert!(note.events().contains(&NoteEvent::Editing(true)));
}

#[test]
fn enter_edits_and_esc_steps_back_twice() {
    let note = open(view("một"));
    note.press(Key::Return);
    let ui = &note.window.inner.ui;
    assert_eq!(ui.get_state(), NoteState::Editing);
    assert_eq!(ui.get_cursor() as usize, "một".len());
    note.press(Key::Escape);
    assert_eq!(ui.get_state(), NoteState::Reading);
    assert!(note.events().contains(&NoteEvent::Editing(false)));
    note.press(Key::Escape);
    assert!(note.events() == [NoteEvent::EscapeToPrevious]);
}

#[test]
fn typing_is_reported_and_enter_continues_a_list() {
    let mut start = view("- một");
    start.editing = true;
    let note = open(start);
    note.press("!");
    assert_eq!(note.changed().as_deref(), Some("- một!"));
    note.press(Key::Return);
    assert_eq!(note.changed().as_deref(), Some("- một!\r\n- "));
    // on the empty item Enter ends the list
    note.press(Key::Return);
    assert_eq!(note.changed().as_deref(), Some("- một!\r\n"));
    note.press("x");
    note.chord(false, "z");
    note.chord(false, "z");
    assert_eq!(note.changed().as_deref(), Some("- một!\r\n- "));
}

#[test]
fn formatting_keys_and_buttons_wrap_and_unwrap() {
    let mut start = view("chữ");
    start.editing = true;
    let note = open(start);
    note.chord(false, "a");
    note.chord(false, "b");
    assert_eq!(note.changed().as_deref(), Some("**chữ**"));
    note.chord(false, "b");
    assert_eq!(note.changed().as_deref(), Some("chữ"));
    note.click("note-format-checklist");
    assert_eq!(note.changed().as_deref(), Some("- [ ] chữ"));
    note.chord(true, "*");
    assert_eq!(note.changed().as_deref(), Some("- chữ"));
    note.chord(true, "&");
    assert_eq!(note.changed().as_deref(), Some("1. chữ"));
    note.chord(true, "H");
    assert!(note.changed().is_some_and(|text| text.starts_with('#')));
}

#[test]
fn paste_keys_ask_and_never_paste_by_themselves() {
    let mut start = view("a");
    start.editing = true;
    let note = open(start);
    note.chord(false, "v");
    assert!(note.events() == [NoteEvent::PasteWanted]);
    note.window
        .inner
        .ui
        .window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: Key::Shift.into(),
        });
    note.press(Key::Insert);
    assert!(note.events() == [NoteEvent::PasteWanted]);
    note.window.insert_text("b\nc").expect("fits");
    assert_eq!(note.changed().as_deref(), Some("ab\r\nc"));
    assert!(
        note.window
            .insert_text(&"x".repeat(tt_core::notes::MAX_NOTE_BYTES))
            .is_err()
    );
}

#[test]
fn the_command_keys_reach_the_engine() {
    let note = open(view("a"));
    for (key, event) in [
        ("n", NoteEvent::New),
        ("w", NoteEvent::Close),
        ("d", NoteEvent::Delete),
        ("f", NoteEvent::AllNotes),
    ] {
        note.chord(false, key);
        assert!(note.events() == [event], "Ctrl+{key}");
    }
    note.chord(true, "T");
    assert!(note.events() == [NoteEvent::Pin(true)]);
    assert!(note.window.inner.ui.get_pinned());
    note.chord(false, "=");
    assert!(note.events() == [NoteEvent::TextSize(15)]);
    note.chord(false, "-");
    assert!(note.events() == [NoteEvent::TextSize(14)]);
}

#[test]
fn rolling_up_shows_the_first_line_and_progress() {
    let note = open(view(LIST));
    note.click("note-roll");
    assert!(note.events() == [NoteEvent::Roll(true)]);
    assert_eq!(
        note.find("note-title").accessible_label().as_deref(),
        Some("Chợ")
    );
    assert_eq!(
        note.find("note-progress").accessible_label().as_deref(),
        Some("1/2")
    );
    note.click("note-roll");
    assert!(note.events() == [NoteEvent::Roll(false)]);
}

#[test]
fn not_saved_is_shown_only_after_a_failure() {
    let note = open(view("a"));
    assert!(!note.has("note-not-saved"));
    note.window.set_not_saved(true);
    assert!(note.has("note-not-saved"));
}

#[test]
fn a_note_of_the_default_width_shows_every_button() {
    let mut start = view("a");
    start.editing = true;
    let note = open(start);
    assert!(!note.has("note-format-more"));
}

#[test]
fn a_narrow_note_moves_buttons_into_more_formatting() {
    let mut start = view("a");
    start.editing = true;
    start.rect.width = 180;
    let note = open(start);
    note.click("note-format-more");
    let popup = note.window.inner.popup.borrow();
    let Some(Popup::Menu { ui, .. }) = popup.as_ref() else {
        panic!("no menu");
    };
    assert!(find(ui, "note-menu-format-code").is_some());
    assert!(find(ui, "note-menu-format-bold").is_none());
}

fn menu(note: &super::Note) -> super::super::ui::MenuWindowUi {
    match note.window.inner.popup.borrow().as_ref() {
        Some(Popup::Menu { ui, .. }) => ui.clone_strong(),
        _ => panic!("no menu"),
    }
}

#[test]
fn the_more_menu_works_from_the_keyboard() {
    let note = open(view("a"));
    note.click("note-more");
    let ui = menu(&note);
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    // New note, New checklist, then Text size
    press(ui.window(), Key::DownArrow.into());
    press(ui.window(), Key::DownArrow.into());
    press(ui.window(), Key::RightArrow.into());
    assert!(note.events() == [NoteEvent::TextSize(15)]);
    press(ui.window(), Key::UpArrow.into());
    press(ui.window(), Key::Return.into());
    assert!(note.events() == [NoteEvent::NewChecklist]);
    assert!(note.window.inner.popup.borrow().is_none());
}

#[test]
fn the_more_menu_offers_the_tool_settings_page_and_closes() {
    let note = open(view("a"));
    note.click("note-more");
    let ui = menu(&note);
    let settings = find(&ui, "note-app-settings").expect("the settings entry");
    assert_eq!(
        settings.accessible_label().as_deref(),
        Some("Desk Notes settings")
    );
    settings.mock_single_click(PointerEventButton::Left);
    settle();
    assert!(note.events() == [NoteEvent::Settings]);
    assert!(note.window.inner.popup.borrow().is_none());
}

#[test]
fn the_picker_names_its_colours_and_chooses_one() {
    let note = open(view("a"));
    note.click("note-colour");
    let ui = match note.window.inner.popup.borrow().as_ref() {
        Some(Popup::Picker(ui)) => ui.clone_strong(),
        _ => panic!("no picker"),
    };
    for name in ["Straw", "Clay", "Sage", "Mist", "Lilac", "Paper"] {
        assert!(labelled(&ui, name).is_some(), "{name}");
    }
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    press(ui.window(), Key::RightArrow.into());
    press(ui.window(), Key::DownArrow.into());
    press(ui.window(), Key::Return.into());
    assert!(note.events() == [NoteEvent::Color(NoteColor::Lilac)]);
}

#[test]
fn a_modifier_held_while_a_note_goes_does_not_stay_down_in_the_next() {
    let first = open(view("a"));
    // Ctrl+W: the window is gone before Ctrl comes up
    first
        .window
        .inner
        .ui
        .window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: Key::Control.into(),
        });
    drop(first);

    // the testing backend can only be set up once, so the second note is opened directly
    let next = NoteWindow::open(view("b"), &LIGHT, guard(), |_| {}).expect("a second note");
    let ui = &next.inner.ui;
    ui.window()
        .dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    settle();
    press(ui.window(), Key::Return.into());
    assert_eq!(ui.get_state(), NoteState::Editing);
}
