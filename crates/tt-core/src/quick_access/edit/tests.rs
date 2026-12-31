use super::*;
use crate::quick_access::{Icon, Size};
use crate::quick_access::{Target, ToolAction};

fn app(id: &str) -> Item {
    Item::new(Target::App(id.into()), None)
}

fn board(groups: &[&[&str]]) -> Board {
    Board {
        groups: groups
            .iter()
            .enumerate()
            .map(|(n, ids)| {
                let mut group = Group::new(format!("G{n}"));
                group.items = ids.iter().map(|id| app(id)).collect();
                group
            })
            .collect(),
        ..Board::default()
    }
}

fn shape(editor: &Editor) -> Vec<String> {
    let groups = &editor.board().groups;
    groups
        .iter()
        .map(|g| g.items.iter().map(Item::display_name).collect())
        .collect()
}

#[test]
fn add_creates_a_group_and_refuses_duplicates() {
    let mut editor = Editor::new(Board::default());
    let added = editor.add(None, app("Calc")).map(|a| a.message);
    assert_eq!(added.as_deref(), Ok("Added “Calc” to Apps."));
    assert_eq!(editor.board().groups[0].color, Color::Neutral);
    assert_eq!(editor.add(None, app("CALC")), Err(AddError::AlreadyAdded));
    assert_eq!(editor.add(Some(7), app("x")), Err(AddError::NotFound));
    assert!(editor.undo());
    assert!(editor.board().groups.is_empty());
    assert!(!editor.undo());
}

#[test]
fn remove_delete_and_undo() {
    let start = board(&[&["a", "b"]]);
    let mut editor = Editor::new(start.clone());
    assert_eq!(
        editor.remove(ItemRef::new(0, 0)).as_deref(),
        Some("Removed a")
    );
    assert_eq!(
        editor.delete_group(0).as_deref(),
        Some("Deleted G0 and 1 pin")
    );
    assert_eq!(editor.remove(ItemRef::new(0, 0)), None);
    assert!(editor.undo() && editor.undo());
    assert_eq!(editor.board(), &start);
}

#[test]
fn empty_or_unchanged_names_record_nothing() {
    let mut editor = Editor::new(board(&[&["a"]]));
    editor.rename_group(0, "  ");
    editor.rename_item(ItemRef::new(0, 0), "");
    editor.rename_item(ItemRef::new(0, 0), "a");
    assert!(!editor.can_undo());
    editor.rename_item(ItemRef::new(0, 0), " Alpha ");
    assert_eq!(shape(&editor), ["Alpha"]);
    editor.rename_item(ItemRef::new(0, 0), "a");
    assert_eq!(editor.board().groups[0].items[0].name, None);
}

#[test]
fn locate_keeps_a_custom_name() {
    let mut start = board(&[&["a", "b"]]);
    start.groups[0].items[0].name = Some("Mine".into());
    let mut editor = Editor::new(start);
    let at = ItemRef::new(0, 0);
    let found = Item::new(Target::App("c".into()), Some("Theirs".into()));
    assert_eq!(editor.locate(at, found).as_deref(), Ok("Located “Mine”."));
    assert_eq!(editor.locate(at, app("B")), Err(AddError::AlreadyAdded));
    // the same target again is not a duplicate of itself
    assert!(editor.locate(at, app("c")).is_ok());
}

#[test]
fn new_groups_take_the_first_unused_hue() {
    let mut editor = Editor::new(Board::default());
    editor.set_color(0, Color::Rose);
    for _ in Color::ALL {
        editor.new_group();
    }
    let colors: Vec<_> = editor.board().groups.iter().map(|g| g.color).collect();
    assert_eq!(colors[..2], [Color::Blue, Color::Rose]);
    assert_eq!(colors[8], Color::Neutral);
    let group = &editor.board().groups[0];
    assert_eq!(
        (group.name.as_str(), group.icon, group.size),
        ("New group", Icon::Folder, Size::Small)
    );
}

#[test]
fn history_holds_fifty_steps() {
    let mut editor = Editor::new(Board::default());
    for _ in 0..MAX_UNDO + 5 {
        editor.new_group();
    }
    let undone = std::iter::from_fn(|| editor.undo().then_some(())).count();
    assert_eq!(undone, MAX_UNDO);
    assert_eq!(editor.board().groups.len(), 5);
}

#[test]
fn a_drag_is_one_step_and_can_be_cancelled() {
    let start = board(&[&["a", "b"], &["c"]]);
    let mut editor = Editor::new(start.clone());
    editor.begin_gesture();
    editor.move_item(ItemRef::new(0, 0), 1, 0);
    editor.move_item(ItemRef::new(1, 0), 1, 9);
    editor.end_gesture();
    assert_eq!(shape(&editor), ["b", "ca"]);
    assert!(editor.undo());
    assert!(!editor.can_undo());
    editor.begin_gesture();
    editor.move_group(0, 1);
    editor.cancel_gesture();
    assert_eq!(editor.board(), &start);
    assert!(!editor.can_undo());
}

#[test]
fn ctrl_arrows_cross_blocks_at_an_edge() {
    // one column of tiles: two items per row
    let mut editor = Editor::new(board(&[&["a", "b", "c"], &["d"]]));
    let down = editor.nudge_item(ItemRef::new(0, 1), Direction::Down, 1);
    assert_eq!(down, Some(ItemRef::new(0, 2)));
    assert_eq!(shape(&editor), ["acb", "d"]);
    let out = editor.nudge_item(ItemRef::new(0, 2), Direction::Right, 1);
    assert_eq!(out, Some(ItemRef::new(1, 0)));
    let back = editor.nudge_item(ItemRef::new(1, 0), Direction::Up, 1);
    assert_eq!(back, Some(ItemRef::new(0, 2)));
    assert_eq!(
        editor.nudge_item(ItemRef::new(0, 0), Direction::Left, 1),
        None
    );
    assert_eq!(
        editor.nudge_item(ItemRef::new(1, 0), Direction::Down, 1),
        None
    );
    assert_eq!(editor.nudge_group(1, Direction::Left), Some(0));
    assert_eq!(editor.nudge_group(0, Direction::Up), None);
    assert_eq!(editor.nudge_group(1, Direction::Down), None);
}

#[test]
fn the_picker_knows_what_is_on_the_board() {
    let mut editor = Editor::new(board(&[&["a"]]));
    let action = Item::new(Target::Action(ToolAction::PickColor), None);
    assert!(!editor.has(&action));
    assert!(editor.add(Some(0), action.clone()).is_ok());
    assert!(editor.has(&action));
}

#[test]
fn import_adds_only_what_is_missing_as_one_step() {
    let app = |id: &str, name: &str| Item::new(Target::App(id.into()), Some(name.into()));
    let mut mine = Group::new("Work");
    mine.items.push(app("Contoso.Mail", "Mail"));
    let mut editor = Editor::new(Board {
        groups: vec![mine],
        ..Board::default()
    });
    let pins = vec![
        app("contoso.mail", "Mail"),
        app("Other.Id", "mail"),
        app("Contoso.Ledger", "Ledger"),
        app("Contoso.Ledger", "Ledger again"),
        app("Contoso.Notes", "Jotter"),
    ];
    assert_eq!(editor.import(pins.clone()), 2);
    let groups = &editor.board().groups;
    assert_eq!(groups[0].name, "Pinned");
    let names: Vec<_> = groups[0].items.iter().map(Item::display_name).collect();
    assert_eq!(names, ["Ledger", "Jotter"]);
    assert_eq!(editor.import(pins), 0);
    assert_eq!(editor.board().groups[0].items.len(), 2);
    assert!(editor.undo());
    assert_eq!(editor.board().groups.len(), 1);
    assert!(!editor.can_undo());
}
