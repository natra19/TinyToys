//! Typing, dragging, resizing, focus and Esc with real input.

use std::thread;
use std::time::Duration;

use desk_notes::windows::NoteEvent;
use tt_win::focus::Target;
use tt_win::input::Modifiers;
use tt_win::test_support::{DesktopSession, OwnWindow, chord, click, move_mouse, skip, type_text};
use tt_win::window_style::Point;
use uiautomation::inputs::{Mouse, MouseButton};
use uiautomation::patterns::UIValuePattern;
use uiautomation::types::{Point as UiPoint, UIProperty};

use crate::harness::{Note, centre, element, open, open_list, px, view};

const VK_ESCAPE: u16 = 0x1B;
const VK_RETURN: u16 = 0x0D;
const VK_7: u16 = 0x37;
const VK_8: u16 = 0x38;
const VK_Z: u16 = 0x5A;

fn session() -> Option<DesktopSession> {
    DesktopSession::acquire()
        .map_err(|error| skip(&error.to_string()))
        .ok()
}

fn pause() {
    thread::sleep(Duration::from_millis(400));
}

#[test]
#[ignore = "uses the real keyboard and mouse"]
fn typing_undo_and_the_two_esc_steps() {
    let Some(session) = session() else { return };
    let note = open(view("- một", (200, 200), (280, 240)), false);
    let target = note.target();
    assert!(target.is_foreground(), "a new note takes the keyboard");
    chord(&session, &target, Modifiers::NONE, VK_RETURN).expect("enter");
    note.wait(|e| *e == NoteEvent::Editing(true))
        .expect("Enter edits");
    pause();
    type_text(&session, &target, " Tiếng Việt có dấu").expect("typing");
    assert_eq!(note.last_text(), "- một Tiếng Việt có dấu");
    chord(&session, &target, Modifiers::NONE, VK_RETURN).expect("enter");
    assert_eq!(note.last_text(), "- một Tiếng Việt có dấu\r\n- ");
    chord(&session, &target, Modifiers::CTRL, VK_Z).expect("undo");
    assert_eq!(note.last_text(), "- một Tiếng Việt có dấu");
    let list = Modifiers {
        shift: true,
        ..Modifiers::CTRL
    };
    chord(&session, &target, list, VK_7).expect("numbered");
    assert_eq!(note.last_text(), "1. một Tiếng Việt có dấu");
    chord(&session, &target, list, VK_8).expect("bulleted");
    assert_eq!(note.last_text(), "- một Tiếng Việt có dấu");
    chord(&session, &target, Modifiers::NONE, VK_ESCAPE).expect("esc");
    note.wait(|e| *e == NoteEvent::Editing(false))
        .expect("the first Esc reads");
    chord(&session, &target, Modifiers::NONE, VK_ESCAPE).expect("esc");
    note.wait(|e| *e == NoteEvent::EscapeToPrevious)
        .expect("the second Esc leaves");
}

fn drag(session: &DesktopSession, note: &Note, from: Point, by: (i32, i32)) {
    session.check_user_idle().expect("idle");
    assert!(note.target().is_foreground(), "the note is in front");
    move_mouse(session, from).expect("move");
    thread::sleep(Duration::from_millis(200));
    Mouse::new()
        .move_time(300)
        .drag_to(
            MouseButton::LEFT,
            &UiPoint::new(from.x + by.0, from.y + by.1),
        )
        .expect("drag");
    pause();
}

#[test]
#[ignore = "uses the real mouse"]
fn the_strip_drags_and_the_edges_resize_down_to_the_minimum() {
    let Some(session) = session() else { return };
    let note = open(view("kéo tôi", (300, 250), (280, 240)), false);
    let start = note.rect();
    let strip = Point {
        x: start.x + start.width / 3,
        y: start.y + px(16),
    };
    drag(&session, &note, strip, (120, 80));
    let moved = note.rect();
    // the first step of the pointer is what tells a drag from a double click
    assert!(
        moved.x - start.x > 60 && moved.y - start.y > 40,
        "{moved:?}"
    );
    assert_eq!((moved.width, moved.height), (start.width, start.height));
    assert!(
        note.wait(|e| matches!(e, NoteEvent::Moved(r) if r.x == moved.x))
            .is_some()
    );

    let right = Point {
        x: moved.x + moved.width - 2,
        y: moved.y + moved.height / 2,
    };
    drag(&session, &note, right, (90, 0));
    let wider = note.rect();
    assert!(wider.width > moved.width + 40, "{wider:?}");

    let corner = Point {
        x: wider.x + wider.width - 2,
        y: wider.y + wider.height - 2,
    };
    drag(&session, &note, corner, (-700, -700));
    let smallest = note.rect();
    assert_eq!((smallest.width, smallest.height), (px(180), px(120)));
    assert!(
        note.wait(|e| matches!(e, NoteEvent::Moved(r) if r.width == px(180)))
            .is_some()
    );
}

#[test]
#[ignore = "uses the real mouse"]
fn a_double_click_rolls_up_and_down() {
    let Some(session) = session() else { return };
    let note = open(view("# Việc\n- [ ] a", (300, 250), (280, 240)), false);
    let start = note.rect();
    let strip = Point {
        x: start.x + start.width / 3,
        y: start.y + px(16),
    };
    for (height, rolled) in [(px(32), true), (start.height, false)] {
        move_mouse(&session, strip).expect("move");
        thread::sleep(Duration::from_millis(600));
        Mouse::new()
            .auto_move(false)
            .double_click_button(MouseButton::LEFT)
            .expect("double click");
        note.wait(|e| *e == NoteEvent::Roll(rolled))
            .expect("rolled");
        pause();
        assert_eq!(note.rect().height, height);
    }
}

#[test]
#[ignore = "uses the real keyboard, mouse and focus"]
fn focus_loss_returns_to_reading_and_a_menu_does_not_count() {
    let Some(session) = session() else { return };
    let note = open(view("chữ", (200, 200), (280, 240)), false);
    note.click(&session, "note-reading");
    note.wait(|e| *e == NoteEvent::Editing(true))
        .expect("a click edits");
    // hovering shows the buttons; the menu is a window of its own
    note.click(&session, "note-more");
    let menu = crate::harness::window_titled("Note menu");
    let menu = tt_win::focus::Target::from_window(menu).expect("menu");
    assert!(menu.is_foreground(), "the menu has the keyboard");
    note.clear_events();
    chord(&session, &menu, Modifiers::NONE, VK_ESCAPE).expect("esc");
    pause();
    assert!(note.target().is_foreground(), "Esc gives the note back");
    let other = OwnWindow::open().expect("a window");
    assert!(other.focus());
    let seen = note.wait(|e| *e == NoteEvent::Blurred);
    assert!(seen.is_some(), "leaving the note is reported");
}

#[test]
#[ignore = "uses the real keyboard and mouse"]
fn a_link_opens_with_ctrl_click_and_a_plain_click_edits() {
    let Some(session) = session() else { return };
    let note = open(
        view(
            "[liên kết dài cho dễ bấm](https://example.com)",
            (200, 200),
            (280, 240),
        ),
        false,
    );
    let target = note.target();
    let rect = note.rect();
    // the first line, under the 32 px strip and its gap
    let link = Point {
        x: rect.x + px(50),
        y: rect.y + px(32 + 8 + 11),
    };
    move_mouse(
        &session,
        Point {
            x: link.x,
            y: rect.y + px(200),
        },
    )
    .expect("move");
    {
        let _held = tt_win::test_support::HeldKeys::press(&session, &target, Modifiers::CTRL)
            .expect("ctrl");
        thread::sleep(Duration::from_millis(200));
        click(&session, &target, link).expect("click");
        let opened = note.wait(|e| matches!(e, NoteEvent::OpenLink(_)));
        assert!(opened == Some(NoteEvent::OpenLink("https://example.com".into())));
    }
    move_mouse(
        &session,
        Point {
            x: link.x,
            y: rect.y + px(200),
        },
    )
    .expect("move");
    pause();
    click(&session, &target, link).expect("click");
    note.wait(|e| *e == NoteEvent::Editing(true))
        .expect("a plain click on a link edits");
}

#[test]
#[ignore = "uses the real focus"]
fn a_restored_note_does_not_take_the_keyboard() {
    let Some(_session) = session() else { return };
    let other = OwnWindow::open().expect("a window");
    assert!(other.focus());
    let mut restored = view("lặng lẽ", (500, 300), (280, 240));
    restored.activate = false;
    restored.pinned = true;
    let _note = open(restored, false);
    pause();
    assert!(other.target().expect("own").is_foreground());
}

/// Emoji between Vietnamese in both normal forms. `KEYEVENTF_UNICODE` sends each half of an
/// emoji as its own key, which the window has to join.
const MIXED: &str = "Việt \u{1F600} Vie\u{302}\u{323}t\u{1F44D}\u{1F3FD} \u{1F468}\u{200D}\u{1F469}\u{2764}\u{FE0F}!";

#[test]
#[ignore = "uses the real keyboard and mouse"]
fn emoji_reach_a_note_and_a_text_field() {
    let Some(session) = session() else { return };
    let mut start = view("", (200, 200), (280, 240));
    start.editing = true;
    let note = open(start, false);
    pause();
    type_text(&session, &note.target(), MIXED).expect("typing");
    assert_eq!(note.last_text(), MIXED);
    drop(note);

    let list = open_list(Vec::new(), Vec::new(), false);
    let target = Target::from_window(list.handle).expect("All notes");
    pause();
    let search = element(list.handle, UIProperty::AutomationId, "notes-search");
    click(&session, &target, centre(&search)).expect("click");
    pause();
    type_text(&session, &target, MIXED).expect("typing");
    pause();
    let value: UIValuePattern = search.get_pattern().expect("a value");
    assert_eq!(value.get_value().expect("the value"), MIXED);
}
