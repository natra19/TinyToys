use super::*;
use crate::quick_access::to_toml;

fn read(text: &str) -> Loaded {
    load(FileState::Content(text.as_bytes()))
}

#[test]
fn missing_and_unreadable_files() {
    let missing = load(FileState::Missing);
    assert!(missing.first_run && missing.board.is_none() && missing.read_only.is_none());
    let unreadable = load(FileState::Unreadable);
    assert_eq!(unreadable.read_only, Some(ReadOnly::Unreadable));
    assert!(!unreadable.first_run && unreadable.action == FileAction::Keep);
}

#[test]
fn invalid_toml_is_renamed() {
    for bytes in [&b"version = "[..], &[0xFF, 0xFE, 0x00][..]] {
        let loaded = load(FileState::Content(bytes));
        assert_eq!(loaded.action, FileAction::RenameToBad);
        assert_eq!(loaded.notice, Some(text::INVALID_LAYOUT));
        assert!(loaded.board.is_none());
    }
}

#[test]
fn a_newer_version_is_shown_and_never_written() {
    let loaded = read("version = 2\n[[group]]\nname = 'A'\ncolor = 'gold'\n");
    assert_eq!(loaded.read_only, Some(ReadOnly::Newer));
    assert_eq!(loaded.action, FileAction::Keep);
    assert_eq!(loaded.board.map(|b| b.groups.len()), Some(1));
}

#[test]
fn bad_keys_use_defaults_and_keep_a_copy() {
    let loaded = read("[[group]]\nname = 3\ncolor = 'gold'\nsize = 'wide'\n");
    assert_eq!(loaded.action, FileAction::CopyToBad);
    let board = loaded.board.unwrap_or_default();
    let group = &board.groups[0];
    assert_eq!(group.name, "Group");
    assert_eq!(
        (group.color, group.icon, group.size, group.view),
        (Color::Neutral, Icon::Folder, Size::Wide, View::Tiles)
    );
}

#[test]
fn a_good_file_needs_no_copy() {
    let loaded = read("version = 1\n[[group]]\n[[group.item]]\ntype='app'\napp_id='a!b'\n");
    assert_eq!(loaded.action, FileAction::Keep);
}

const MIXED: &str = r#"
version = 1
theme = "x"
[other]
key = 1
[[group]]
name = "A"
pinned = true
[[group.item]]
type = "widget"
data = [1, 2]
[[group.item]]
type = "action"
id = "pick-color"
note = "mine"
[[group.item]]
type = "action"
id = "from-the-future"
[[group.item]]
type = "file"
path = "relative.txt"
[[group.item]]
type = "app"
[[group.item]]
type = "folder"
path = '%USERPROFILE%\Documents'
name = "Docs"
"#;

#[test]
fn bad_items_and_unknown_keys_survive_a_round_trip() {
    let first = read(MIXED);
    assert_eq!(first.action, FileAction::CopyToBad);
    let board = first.board.unwrap_or_default();
    assert_eq!(board.groups[0].items.len(), 2);
    let written = to_toml(&board).unwrap_or_default();
    let second = read(&written).board.unwrap_or_default();
    assert_eq!(second, board);
    for kept in [
        "theme",
        "[other]",
        "pinned",
        "mine",
        "widget",
        "from-the-future",
        "relative.txt",
    ] {
        assert!(written.contains(kept), "{kept}");
    }
    // written after the visible ones
    assert!(written.find("pick-color") < written.find("widget"));
}

#[test]
fn an_empty_board_round_trips() {
    let written = to_toml(&Board::default()).unwrap_or_default();
    let loaded = read(&written);
    assert_eq!(loaded.board, Some(Board::default()));
    assert!(!loaded.first_run);
}

const OLD_DEFAULT: &str = r#"version = 1
[[group]]
name = "TinyToys"
color = "lilac"
icon = "wrench"
size = "wide"
view = "tiles"
[[group.item]]
type = "action"
id = "pick-color"
[[group.item]]
type = "action"
id = "open-converter"
"#;

#[test]
fn the_untouched_default_of_earlier_versions_counts_as_first_run() {
    let loaded = read(OLD_DEFAULT);
    assert!(loaded.first_run && loaded.board.is_none());
}

#[test]
fn anything_edited_is_left_alone() {
    let reordered = OLD_DEFAULT.replace("pick-color", "new-note");
    let renamed = OLD_DEFAULT.replace("\"TinyToys\"", "\"Mine\"");
    let recoloured = OLD_DEFAULT.replace("lilac", "blue");
    let named = OLD_DEFAULT.replace(
        "id = \"pick-color\"",
        "id = \"pick-color\"\nname = \"Pick\"",
    );
    let two = format!("{OLD_DEFAULT}[[group]]\nname = \"B\"\n");
    let app = format!("{OLD_DEFAULT}[[group.item]]\ntype = \"app\"\napp_id = \"a!b\"\n");
    let order = OLD_DEFAULT.replace("open-converter", "pick-color");
    for text in [renamed, recoloured, named, two, app, order] {
        assert!(!read(&text).first_run, "{text}");
    }
    // `new-note` then `open-converter` is still table order
    assert!(read(&reordered).first_run);
}
