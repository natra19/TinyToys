use std::fs;
use std::path::Path;

use tt_core::quick_access::{Board, ReadOnly, pinned_group};

use super::*;

fn folder() -> tempfile::TempDir {
    tempfile::tempdir().expect("temporary folder")
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("lists")
        .map(|entry| {
            entry
                .expect("entry")
                .file_name()
                .to_string_lossy()
                .into_owned()
        })
        .collect();
    names.sort();
    names
}

fn board() -> Board {
    let mut board = Board::default();
    board.groups.push(pinned_group());
    board
}

const ODD: &str = "version = 1\n[[group]]\nname = \"Odd\"\ncolor = \"mauve\"\n";

#[test]
fn a_missing_file_is_first_run_and_nothing_is_written() {
    let folder = folder();
    let (_, loaded) = Store::open(folder.path());
    assert!(loaded.first_run && loaded.board.is_none());
    assert!(names(folder.path()).is_empty());
}

#[test]
fn an_invalid_file_is_renamed_at_load() {
    let folder = folder();
    fs::write(folder.path().join(FILE), "not = [toml").expect("written");
    let (_, loaded) = Store::open(folder.path());
    assert!(loaded.notice.is_some() && loaded.board.is_none());
    let names = names(folder.path());
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("quick-access.toml.bad-"), "{names:?}");
}

#[test]
fn a_rejected_value_is_copied_once_before_the_first_write_only() {
    let folder = folder();
    fs::write(folder.path().join(FILE), ODD).expect("written");
    let (mut store, loaded) = Store::open(folder.path());
    let (_, again) = Store::open(folder.path());
    assert_eq!(names(folder.path()), [FILE], "opening copies nothing");
    assert_eq!(loaded.board, again.board);
    let board = loaded.board.expect("a board");
    store.save(&board).expect("saved");
    store.save(&board).expect("saved");
    let names = names(folder.path());
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names[1].starts_with("quick-access.toml.bad-"));
    assert_eq!(names[2], "quick-access.toml.bak");
    let kept = fs::read_to_string(folder.path().join(&names[1])).expect("read");
    assert_eq!(kept, ODD);
    let backup = fs::read_to_string(folder.path().join(&names[2])).expect("read");
    assert_eq!(backup, ODD, "the backup is of the file before the session");
}

#[test]
fn a_newer_file_is_never_written() {
    let folder = folder();
    fs::write(folder.path().join(FILE), "version = 2\n").expect("written");
    let (mut store, loaded) = Store::open(folder.path());
    assert_eq!(loaded.read_only, Some(ReadOnly::Newer));
    let board = board();
    assert!(matches!(store.save(&board), Err(SaveError::ReadOnly)));
    assert_eq!(names(folder.path()), [FILE]);
}

#[test]
fn the_first_save_of_a_new_layout_makes_the_folder_and_only_the_file() {
    let folder = folder();
    let inner = folder.path().join("data");
    let (mut store, _) = Store::open(&inner);
    store.save(&board()).expect("saved");
    assert_eq!(names(&inner), [FILE]);
}
