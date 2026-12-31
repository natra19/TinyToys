use super::*;
use crate::quick_access::{Color, FileState, Target, load, pinned_group, to_toml};

fn app(id: &str) -> Item {
    Item::new(Target::App(id.into()), Some(id.into()))
}

fn loose_board(names: &[&str]) -> Board {
    let mut group = pinned_group();
    group.items = names.iter().map(|n| app(n)).collect();
    Board {
        groups: vec![group],
        ..Board::default()
    }
}

#[test]
fn group_pins_replaces_target_slot_and_initial_rename_is_one_undo_step() {
    let start = loose_board(&["Edge", "Outlook", "Excel", "Word"]);
    let mut editor = Editor::new(start.clone());
    // Drag Edge (0) onto Outlook (1): Outlook first, Edge second, takes slot 0 (Outlook's place after removing Edge)
    let grouped = editor
        .group_pins(ItemRef::new(0, 1), ItemRef::new(0, 0))
        .expect("grouped");
    assert_eq!(grouped.slot, 0);
    assert_eq!(grouped.name, "Outlook & Edge");
    let folder = &editor.board().groups[grouped.folder];
    assert_eq!(folder.color, Color::Lilac);
    let members: Vec<&str> = folder.items.iter().map(Item::display_name).collect();
    assert_eq!(members, ["Outlook", "Edge"]);
    assert_eq!(
        editor.board().slots(),
        [
            BoardSlot::Folder(grouped.folder),
            BoardSlot::Pin(ItemRef::new(0, 0)), // Excel
            BoardSlot::Pin(ItemRef::new(0, 1)), // Word
        ]
    );

    // Initial rename stays in the same Undo step
    editor.rename_group_initial(grouped.folder, "Work");
    assert_eq!(editor.board().groups[grouped.folder].name, "Work");
    assert!(editor.undo());
    assert_eq!(editor.board(), &start);
    assert!(!editor.can_undo());
}

#[test]
fn add_to_folder_move_slot_and_ungroup_keep_order_and_round_trip() {
    let mut editor = Editor::new(loose_board(&["Edge", "Outlook", "Excel", "Word"]));
    let grouped = editor
        .group_pins(ItemRef::new(0, 1), ItemRef::new(0, 0))
        .expect("grouped");
    // Add Word (now loose index 1) to folder
    let added = editor
        .add_to_folder(ItemRef::new(0, 1), grouped.folder)
        .expect("added");
    assert_eq!(added, ItemRef::new(grouped.folder, 2));

    // Move folder from slot 0 to slot 1 (after Excel)
    assert!(editor.move_slot(0, 1));
    assert_eq!(
        editor.board().slots(),
        [
            BoardSlot::Pin(ItemRef::new(0, 0)),
            BoardSlot::Folder(grouped.folder),
        ]
    );

    // TOML round-trip preserves exact slot order via `at`
    let saved = to_toml(editor.board()).expect("toml");
    let reloaded = load(FileState::Content(saved.as_bytes()))
        .board
        .expect("reloaded");
    assert_eq!(reloaded.slots(), editor.board().slots());

    // Ungroup puts members back where the folder was (slot 1, after Excel)
    let msg = editor.ungroup_folder(grouped.folder).expect("ungrouped");
    assert_eq!(msg, "Ungrouped Outlook & Edge");
    let loose_names: Vec<&str> = editor.board().groups[0]
        .items
        .iter()
        .map(Item::display_name)
        .collect();
    assert_eq!(loose_names, ["Excel", "Outlook", "Edge", "Word"]);
}

#[test]
fn removing_or_moving_out_down_to_one_item_dissolves_folder_in_place() {
    let mut editor = Editor::new(loose_board(&["Edge", "Outlook", "Excel"]));
    let grouped = editor
        .group_pins(ItemRef::new(0, 1), ItemRef::new(0, 0))
        .expect("grouped");
    // Folder at slot 0 has [Outlook, Edge], Excel at slot 1.
    // Move Edge out to slot 2 (after Excel): folder dissolves and Outlook stays at slot 0!
    editor
        .move_out_of_folder(ItemRef::new(grouped.folder, 1), Some(2))
        .expect("moved out");
    assert_eq!(editor.board().groups.len(), 1);
    let names: Vec<&str> = editor.board().groups[0]
        .items
        .iter()
        .map(Item::display_name)
        .collect();
    assert_eq!(names, ["Outlook", "Excel", "Edge"]);
    // One undo restores the folder!
    assert!(editor.undo());
    assert_eq!(editor.board().groups.len(), 2);

    // Removing an item also dissolves a 2-item folder
    let msg = editor
        .remove_pin(ItemRef::new(grouped.folder, 1))
        .expect("removed");
    assert_eq!(msg, "Removed Edge");
    assert_eq!(editor.board().groups.len(), 1);
    let names: Vec<&str> = editor.board().groups[0]
        .items
        .iter()
        .map(Item::display_name)
        .collect();
    assert_eq!(names, ["Outlook", "Excel"]);
}

#[test]
fn unknown_data_protects_folder_from_ungroup_delete_and_dissolve() {
    let raw = r#"
version = 1
[[group]]
name = "Pinned"
[[group.item]]
type = "app"
app_id = "edge"
[[group]]
name = "Future"
future_flag = 42
[[group.item]]
type = "app"
app_id = "a"
[[group.item]]
type = "app"
app_id = "b"
[[group.item]]
type = "widget"
"#;
    let board = load(FileState::Content(raw.as_bytes()))
        .board
        .expect("board");
    let mut editor = Editor::new(board);
    assert_eq!(editor.ungroup_folder(1), Err(FolderError::UnknownData));
    assert_eq!(editor.delete_folder(1), Err(FolderError::UnknownData));
    // Removing down to 1 visible item must NOT dissolve because of unknown data!
    editor.remove_pin(ItemRef::new(1, 0)).expect("removed");
    assert_eq!(editor.board().groups.len(), 2);
    let saved = to_toml(editor.board()).expect("toml");
    assert!(saved.contains("future_flag = 42"));
    assert!(saved.contains("widget"));
}

#[test]
fn existing_layout_without_pinned_creates_loose_only_when_needed_and_undo_removes_it() {
    let raw = r#"
version = 1
[[group]]
name = "Work"
color = "blue"
[[group.item]]
type = "app"
app_id = "a"
[[group.item]]
type = "app"
app_id = "b"
[[group]]
name = "Empty"
color = "teal"
"#;
    let start = load(FileState::Content(raw.as_bytes()))
        .board
        .expect("board");
    assert_eq!(start.loose_group(), None);
    assert_eq!(start.slots(), [BoardSlot::Folder(0), BoardSlot::Folder(1)]);

    let mut editor = Editor::new(start.clone());
    editor.ungroup_folder(0).expect("ungrouped");
    assert_eq!(editor.board().loose_group(), Some(0));
    assert_eq!(editor.board().groups[0].loose, Some(true));
    assert_eq!(editor.board().groups[0].items.len(), 2);
    // Empty folder stays at slot 2
    assert_eq!(
        editor.board().slots(),
        [
            BoardSlot::Pin(ItemRef::new(0, 0)),
            BoardSlot::Pin(ItemRef::new(0, 1)),
            BoardSlot::Folder(1),
        ]
    );
    assert!(editor.undo());
    assert_eq!(editor.board(), &start);
}

#[test]
fn renamed_loose_group_stays_loose_via_marker() {
    let raw = r#"
version = 1
[[group]]
name = "My Home"
loose = true
[[group.item]]
type = "app"
app_id = "a"
[[group]]
name = "Pinned"
[[group.item]]
type = "app"
app_id = "b"
"#;
    let board = load(FileState::Content(raw.as_bytes()))
        .board
        .expect("board");
    assert_eq!(board.loose_group(), Some(0));
    assert_eq!(
        board.slots(),
        [BoardSlot::Pin(ItemRef::new(0, 0)), BoardSlot::Folder(1)]
    );
}

fn read(raw: &str) -> Board {
    load(FileState::Content(raw.as_bytes()))
        .board
        .expect("board")
}

#[test]
fn without_a_pinned_group_every_group_is_a_folder_until_loose_pins_are_needed() {
    let board = read(
        "version = 1\n[[group]]\nname = \"Work\"\ncolor = \"rose\"\n\
         [[group.item]]\ntype = \"app\"\napp_id = \"a\"\n[[group]]\nname = \"Empty\"\n",
    );
    assert_eq!(board.loose_group(), None);
    assert_eq!(board.slots(), [BoardSlot::Folder(0), BoardSlot::Folder(1)]);
    assert_eq!(board.groups[0].color, Color::Rose);

    let mut editor = Editor::new(board);
    editor.ungroup_folder(0).expect("ungrouped");
    let board = editor.board();
    assert_eq!(
        board.groups[board.loose_group().expect("made")].items.len(),
        1
    );
    assert_eq!(board.tile_count(), 2, "the empty group stays until deleted");
}

#[test]
fn positions_past_the_end_are_clamped_and_unknown_keys_are_written_back() {
    let board = read(
        "version = 1\nmood = 1\n[[group]]\nname = \"Pinned\"\n\
         [[group.item]]\ntype = \"app\"\napp_id = \"a\"\nnote = \"kept\"\n\
         [[group]]\nname = \"Far\"\nat = 99\nfuture = true\n",
    );
    assert_eq!(board.slots()[1], BoardSlot::Folder(1));
    let mut editor = Editor::new(board);
    assert_eq!(editor.ungroup_folder(1), Err(FolderError::UnknownData));
    assert_eq!(editor.delete_folder(1), Err(FolderError::UnknownData));
    let written = to_toml(editor.board()).expect("written");
    for kept in [
        "version = 1",
        "mood = 1",
        "note = \"kept\"",
        "future = true",
    ] {
        assert!(written.contains(kept), "{kept}: {written}");
    }
}
