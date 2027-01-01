use std::cell::RefCell;
use std::rc::Rc;

use i_slint_backend_testing::ElementQuery;
use slint::platform::PointerEventButton;
use slint::{ComponentHandle, Model};
use tt_core::notes::{NoteColor, NoteId};

use super::{find, guard, labelled, settle};
use crate::windows::{AllNotesWindow, ListEvent, Row};

fn id(digit: u8) -> NoteId {
    format!("20261226-10000{digit}-00a{digit}")
        .parse()
        .expect("an id")
}

fn row(digit: u8, title: &str) -> Row {
    Row {
        id: id(digit),
        color: NoteColor::Sage,
        title: title.into(),
        second: String::new(),
        progress: (digit == 1).then_some((2, 5)),
        edited: None,
        open: digit == 1,
        pinned: digit == 1,
        unreadable: false,
        body: title.into(),
    }
}

fn open() -> (AllNotesWindow, Rc<RefCell<Vec<ListEvent>>>) {
    i_slint_backend_testing::init_no_event_loop();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = seen.clone();
    let list = AllNotesWindow::open(&super::LIGHT, guard(), move |event| {
        log.borrow_mut().push(event);
    })
    .expect("the list");
    list.set_rows(vec![row(1, "Ghi chú đầu"), row(2, "Danh sách")]);
    list.set_trash(vec![row(3, "Cũ")], 30);
    settle();
    (list, seen)
}

fn click(list: &AllNotesWindow, id: &str) {
    find(&list.inner.ui, id)
        .unwrap_or_else(|| panic!("no element {id}"))
        .mock_single_click(PointerEventButton::Left);
    settle();
}

fn search(list: &AllNotesWindow, query: &str) {
    find(&list.inner.ui, "notes-search")
        .expect("the field")
        .set_accessible_value(query);
    settle();
}

#[test]
fn search_ignores_case_and_diacritics() {
    let (list, _) = open();
    search(&list, "GHI CHU");
    assert_eq!(list.inner.ui.get_rows().row_count(), 1);
    search(&list, "dau");
    assert_eq!(list.inner.ui.get_rows().row_count(), 1);
    search(&list, "không có");
    assert_eq!(list.inner.ui.get_rows().row_count(), 0);
    assert_eq!(
        list.inner.ui.get_empty_text(),
        "No notes match \"không có\"."
    );
}

#[test]
fn a_row_says_its_progress_and_state_and_opens() {
    let (list, seen) = open();
    let first = find(&list.inner.ui, &format!("notes-row-{}", id(1))).expect("row");
    assert_eq!(first.accessible_label().as_deref(), Some("Ghi chú đầu"));
    assert_eq!(
        first.accessible_description().as_deref(),
        Some("2/5 Open \u{b7} Pinned")
    );
    click(&list, &format!("notes-row-{}", id(1)));
    click(&list, &format!("notes-delete-{}", id(2)));
    click(&list, "notes-new");
    assert_eq!(
        seen.take(),
        [
            ListEvent::Open(id(1)),
            ListEvent::Delete(id(2)),
            ListEvent::New
        ]
    );
}

#[test]
fn deleting_for_good_asks_first() {
    let (list, seen) = open();
    click(&list, "notes-tab-trash");
    let ui = &list.inner.ui;
    assert_eq!(ui.get_info(), "Notes are removed after 30 days.");
    click(&list, &format!("notes-restore-{}", id(3)));
    click(&list, &format!("notes-forever-{}", id(3)));
    assert_eq!(seen.take(), [ListEvent::Restore(id(3))]);
    assert!(labelled(ui, "Delete permanently").is_none());
    click(&list, &format!("notes-cancel-{}", id(3)));
    assert!(seen.borrow().is_empty());
    click(&list, &format!("notes-forever-{}", id(3)));
    click(&list, &format!("notes-confirm-{}", id(3)));
    assert_eq!(seen.take(), [ListEvent::DeleteForever(id(3))]);
}

#[test]
fn empty_states_and_escape() {
    let (list, seen) = open();
    list.set_rows(Vec::new());
    assert_eq!(list.inner.ui.get_empty_text(), "No notes yet.");
    search(&list, "a");
    let window = list.inner.ui.window();
    window.dispatch_event(slint::platform::WindowEvent::WindowActiveChanged(true));
    super::press(window, slint::platform::Key::Escape.into());
    assert_eq!(list.inner.ui.get_query(), "");
    super::press(window, slint::platform::Key::Escape.into());
    settle();
    assert_eq!(seen.take(), [ListEvent::Closed]);
    assert!(
        ElementQuery::from_root(&list.inner.ui)
            .match_id("NotesWindowUi::nothing")
            .find_first()
            .is_none()
    );
}

#[test]
fn the_settings_button_asks_for_the_tool_page() {
    let (list, seen) = open();
    click(&list, "notes-app-settings");
    assert_eq!(seen.take(), [ListEvent::Settings]);
}
