//! The board: tiles and folders, filtering, the keyboard, and the open folder.

use i_slint_backend_testing::AccessibleRole;
use slint::platform::Key;

use super::fake::Setup;
use super::fixtures::{LOOSE, SMALL};

#[test]
fn pins_and_folders_have_their_ids_and_names() {
    let setup = Setup::open(Some(SMALL));
    assert_eq!(
        setup.shown(),
        ["Tools, group, 2 apps", "Đồ nghề, group, 3 apps"]
    );
    for id in [
        "qa-filter",
        "qa-add",
        "qa-open-settings",
        "qa-hint",
        "qa-view-pinned",
        "qa-view-all",
        "qa-view-recent",
        "qa-more",
    ] {
        assert!(setup.find(id).is_some(), "{id}");
    }
    let folder = setup.element("qa-group-0");
    assert_eq!(folder.accessible_role(), Some(AccessibleRole::ListItem));
    assert_eq!(folder.accessible_item_selected(), Some(true));
    assert!(setup.find("qa-invite-add").is_none());
}

#[test]
fn a_folder_opens_over_the_board_and_esc_closes_only_it() {
    let setup = Setup::open(Some(SMALL));
    setup.key(Key::DownArrow);
    setup.key(Key::Return);
    assert!(setup.find("qa-folder").is_some());
    assert_eq!(
        setup.shown(),
        ["Pick a color, Tools", "Turn Awake on or off, Tools"]
    );
    setup.key(Key::RightArrow);
    assert_eq!(setup.selected(), "Turn Awake on or off");
    setup.key(Key::Escape);
    assert!(setup.find("qa-folder").is_none() && setup.popup.is_open());
    assert_eq!(setup.selected(), "Tools");
}

#[test]
fn typing_finds_pins_inside_folders_ignoring_case_and_diacritics() {
    let setup = Setup::open(Some(SMALL));
    setup.type_text("NGAN SACH");
    assert_eq!(setup.shown(), ["Ngân sách.xlsx, Đồ nghề"]);
    assert_eq!(setup.selected(), "Ngân sách.xlsx");
    assert_eq!(setup.qa(|qa| qa.get_hint()), "Enter opens");
    assert!(setup.qa(|qa| qa.get_searching()));
}

#[test]
fn no_match_says_so_and_esc_clears_before_it_closes() {
    let setup = Setup::open(Some(LOOSE));
    setup.type_text("zzz");
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "Nothing matches “zzz”");
    assert!(setup.shown().is_empty());
    setup.key(Key::Return);
    setup.key(Key::Escape);
    assert!(setup.popup.is_open());
    assert_eq!(setup.shown().len(), 5);
    assert_eq!(setup.qa(|qa| qa.get_empty_title()), "");
    setup.key(Key::Escape);
    assert!(!setup.popup.is_open());
    assert_eq!(setup.lines(), ["restore"]);
}

#[test]
fn arrows_move_on_the_board_and_up_from_the_top_returns_to_the_filter() {
    let setup = Setup::open(Some(LOOSE));
    assert_eq!(setup.selected(), "Pick a color");
    setup.key(Key::DownArrow);
    assert_eq!(setup.selected(), "Pick a color", "only the keyboard moved");
    setup.key(Key::RightArrow);
    assert_eq!(setup.selected(), "Turn Awake on or off");
    setup.key(Key::UpArrow);
    // back in the filter, where the arrows move the caret and not the selection
    setup.key(Key::RightArrow);
    assert_eq!(setup.selected(), "Turn Awake on or off");
}

#[test]
fn typing_on_the_board_goes_to_the_filter_with_the_caret_at_the_end() {
    let setup = Setup::open(Some(LOOSE));
    setup.type_text("co");
    setup.key(Key::DownArrow);
    setup.type_text("nt");
    let value = setup.element("qa-filter").accessible_value();
    assert_eq!(value.as_deref(), Some("cont"));
}

#[test]
fn alt_and_a_number_change_the_view() {
    let setup = Setup::open(Some(LOOSE));
    let alt = |key: &str| {
        let ui = setup.ui();
        let window = slint::ComponentHandle::window(&ui);
        window.dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: Key::Alt.into(),
        });
        setup.key(key);
        window.dispatch_event(slint::platform::WindowEvent::KeyReleased {
            text: Key::Alt.into(),
        });
    };
    alt("2");
    assert_eq!(setup.qa(|qa| qa.get_view()), 1);
    alt("3");
    assert_eq!(setup.qa(|qa| qa.get_view()), 2);
    setup.key(Key::Escape);
    assert_eq!(setup.qa(|qa| qa.get_view()), 0);
    assert!(setup.popup.is_open());
}
