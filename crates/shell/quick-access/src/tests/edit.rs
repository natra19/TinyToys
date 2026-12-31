//! Changing the layout by menus and keys, and what reaches the file.

use slint::SharedString;
use slint::platform::Key;

use super::fake::Setup;
use super::fixtures::{LOOSE, SMALL};

fn key(key: Key) -> SharedString {
    key.into()
}

/// The names of the saved items of every group, in file order.
fn saved(setup: &Setup) -> Vec<Vec<String>> {
    let text = setup.file().expect("a file");
    let table: toml::Table = text.parse().expect("toml");
    let groups = table["group"].as_array().expect("groups");
    groups
        .iter()
        .map(|group| {
            let items = group.get("item").and_then(|items| items.as_array());
            let items = items.into_iter().flatten();
            items
                .map(|item| {
                    let keys = ["name", "id", "app_id", "path"];
                    let found = keys.iter().find_map(|key| item.get(key));
                    found.and_then(|v| v.as_str()).unwrap_or("?").to_owned()
                })
                .collect()
        })
        .collect()
}

#[test]
fn ctrl_g_and_enter_group_two_pins() {
    let setup = Setup::open(Some(LOOSE));
    setup.key(key(Key::DownArrow));
    setup.ctrl("g");
    setup.key(key(Key::RightArrow));
    setup.key(key(Key::Return));
    assert!(setup.find("qa-rename").is_some());
    setup.key(key(Key::Return));
    assert_eq!(saved(&setup).len(), 2);
    assert_eq!(saved(&setup)[1], ["awake-toggle", "pick-color"]);
}

#[test]
fn ungroup_puts_the_members_where_the_folder_was() {
    let setup = Setup::open(Some(SMALL));
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Menu));
    setup.click("qa-ungroup-0");
    assert_eq!(setup.shown()[0], "Pick a color, Pinned");
    assert_eq!(setup.shown()[1], "Turn Awake on or off, Pinned");
    assert_eq!(setup.shown()[2], "Đồ nghề, group, 3 apps");
    setup.click("qa-undo");
    assert_eq!(setup.shown()[0], "Tools, group, 2 apps");
}

#[test]
fn deleting_a_folder_asks_first() {
    let setup = Setup::open(Some(SMALL));
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Delete));
    assert!(setup.find("qa-card").is_some());
    assert_eq!(setup.file().as_deref(), Some(SMALL));
    setup.click("qa-card-primary");
    assert_eq!(setup.shown(), ["Đồ nghề, group, 3 apps"]);
}

#[test]
fn removing_down_to_one_member_dissolves_the_folder() {
    let setup = Setup::open(Some(SMALL));
    setup.click("qa-group-0");
    setup.key(key(Key::Delete));
    assert!(setup.find("qa-folder").is_none());
    assert_eq!(setup.shown()[0], "Turn Awake on or off, Pinned");
}

#[test]
fn f2_renames_a_folder_and_esc_keeps_the_old_name() {
    let setup = Setup::open(Some(SMALL));
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::F2));
    setup.type_text("Kit");
    setup.key(key(Key::Escape));
    assert_eq!(setup.shown()[0], "Tools, group, 2 apps");
    setup.key(key(Key::F2));
    setup.type_text("Kit");
    setup.key(key(Key::Return));
    assert_eq!(setup.shown()[0], "Kit, group, 2 apps");
}

#[test]
fn a_read_only_layout_cannot_be_changed() {
    let newer = SMALL.replace("version = 1", "version = 9");
    let setup = Setup::open(Some(&newer));
    assert_eq!(setup.element("qa-add").accessible_enabled(), Some(false));
    assert_eq!(setup.element("qa-more").accessible_enabled(), Some(false));
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Delete));
    assert!(setup.find("qa-card").is_none());
    assert_eq!(setup.file().as_deref(), Some(newer.as_str()));
}

#[test]
fn a_damaged_file_is_copied_before_the_first_edit_and_keeps_the_bad_item() {
    let damaged = format!("{LOOSE}[[group.item]]\ntype = \"gizmo\"\n");
    let setup = Setup::open(Some(&damaged));
    let copies = |setup: &Setup, kind: &str| -> Vec<String> {
        let folder = std::fs::read_dir(setup.folder.path()).expect("folder");
        folder
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(kind))
            .map(|entry| std::fs::read_to_string(entry.path()).expect("copy"))
            .collect()
    };
    assert!(copies(&setup, ".bad-").is_empty(), "nothing before an edit");
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Delete));
    assert_eq!(copies(&setup, ".bad-"), std::slice::from_ref(&damaged));
    assert_eq!(copies(&setup, ".bak"), [damaged]);
    assert!(setup.file().expect("a file").contains("gizmo"));
}

#[test]
fn unknown_keys_survive_a_change() {
    let layout = SMALL.replace("size = \"wide\"\n", "size = \"wide\"\nfuture = 3\n");
    let setup = Setup::open(Some(&layout));
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::F2));
    setup.type_text("Kit");
    setup.key(key(Key::Return));
    let file = setup.file().expect("a file");
    assert!(file.contains("future = 3") && file.contains("size = \"wide\""));
    assert!(file.contains("version = 1"));
}

#[test]
fn a_failed_write_is_kept_and_tried_again() {
    let setup = Setup::open(Some(LOOSE));
    // a folder where the backup goes makes the write fail
    let blocked = setup.folder.path().join("quick-access.toml.bak");
    std::fs::create_dir(&blocked).expect("folder");
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Delete));
    assert_eq!(setup.label("qa-error"), "Couldn't save your layout.");
    assert_eq!(setup.file().as_deref(), Some(LOOSE));
    std::fs::remove_dir(&blocked).expect("removed");
    setup.popup.close();
    setup.settle();
    assert_eq!(saved(&setup)[0].len(), 4);
}

#[test]
fn a_restored_layout_is_not_written_over() {
    let setup = Setup::open(Some(LOOSE));
    let file = setup.folder.path().join("quick-access.toml");
    std::fs::remove_file(&file).expect("restored");
    setup.key(key(Key::DownArrow));
    setup.key(key(Key::Delete));
    assert!(setup.file().is_none());
    assert!(!setup.popup.is_open());
}

#[test]
fn an_empty_group_shows_until_it_is_deleted() {
    let layout = format!("{LOOSE}[[group]]\nname = \"Later\"\n");
    let setup = Setup::open(Some(&layout));
    assert_eq!(setup.shown()[5], "Later, group, 0 apps");
}
