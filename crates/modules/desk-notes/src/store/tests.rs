use std::fs::{self, File};
use std::io;
use std::path::Path;
use std::time::{Duration, SystemTime};

use tt_core::paths::Environment;

use super::*;

const ID: &str = "20261226-101500-00aa";

fn open(root: &Path) -> Store {
    let environment = Environment {
        data_dir: Some(root.into()),
        ..Environment::default()
    };
    Store::open(&AppPaths::resolve(&environment).expect("paths")).expect("open")
}

/// A file in the notes folder, last written `age` seconds ago.
fn put(root: &Path, name: &str, text: &str, age: u64) {
    let folder = root.join("notes");
    fs::create_dir_all(&folder).expect("folder");
    fs::write(folder.join(name), text).expect("write");
    File::options()
        .write(true)
        .open(folder.join(name))
        .and_then(|f| f.set_modified(SystemTime::now() - Duration::from_secs(age)))
        .expect("set time");
}

fn note(root: &Path) -> Option<String> {
    fs::read_to_string(root.join("notes").join(format!("{ID}.md"))).ok()
}

fn texts(folder: &Path) -> Vec<String> {
    let mut texts: Vec<String> = fs::read_dir(folder)
        .expect("read folder")
        .map(|e| e.expect("entry").path())
        .filter(|p| p.is_file())
        .map(|p| String::from_utf8_lossy(&fs::read(p).expect("read")).into_owned())
        .collect();
    texts.sort();
    texts
}

/// The texts of the notes folder and of Trash after opening.
fn recovered(files: &[(&str, &str, u64)]) -> (Vec<String>, Vec<String>) {
    let root = tempfile::tempdir().expect("temporary folder");
    for (suffix, text, age) in files {
        let name = match *suffix {
            "" => format!("{ID}.md"),
            suffix => format!("{ID}.md.{suffix}"),
        };
        put(root.path(), &name, text, *age);
    }
    open(root.path());
    (
        texts(&root.path().join("notes")),
        texts(&root.path().join("notes").join("trash")),
    )
}

/// The suffix of a complete leftover written to replace `text`.
fn based_on(text: &str) -> String {
    format!("t.{}.tt-new", Stamp::of(text).tag())
}

#[test]
fn a_missing_note_comes_back_from_its_only_leftover() {
    for suffix in ["a.tt-new", "a.tt-bak", "a.tt-tmp"] {
        let (notes, trash) = recovered(&[(suffix, "only copy", 0)]);
        assert_eq!(notes, ["only copy"], "{suffix}");
        assert!(trash.is_empty(), "{suffix}");
    }
}

#[test]
fn the_newest_whole_version_wins_and_a_partial_one_is_kept_aside() {
    let (notes, trash) = recovered(&[
        ("a.tt-bak", "old", 60),
        ("b.tt-new", "new", 30),
        ("c.tt-tmp", "newest but cut", 0),
    ]);

    assert_eq!(notes, ["new"]);
    assert_eq!(trash, ["newest but cut"]);
}

#[test]
fn of_two_complete_versions_the_other_goes_to_trash() {
    let (notes, trash) = recovered(&[("a.tt-new", "first", 60), ("b.tt-new", "second", 0)]);

    assert_eq!(notes, ["second"]);
    assert_eq!(trash, ["first"]);
}

#[test]
fn a_finished_save_that_was_not_swapped_in_is_completed() {
    let new = based_on("old");

    let (notes, trash) = recovered(&[("", "old", 60), (&new, "new", 0)]);

    assert_eq!(notes, ["new"]);
    assert!(trash.is_empty());
}

#[test]
fn a_leftover_based_on_something_else_leaves_the_note_alone() {
    let new = based_on("what was there before");

    let (notes, trash) = recovered(&[("", "edited elsewhere", 0), (&new, "mine", 60)]);

    assert_eq!(notes, ["edited elsewhere"]);
    assert_eq!(trash, ["mine"]);
}

#[test]
fn replaced_and_redundant_leftovers_are_removed() {
    let (notes, trash) = recovered(&[
        ("", "current text", 0),
        ("a.tt-bak", "previous", 60),
        ("b.tt-new", "current text", 30),
        ("c.tt-tmp", "curr", 30),
        ("d.tt-tmp", "", 30),
    ]);

    assert_eq!(notes, ["current text"]);
    assert!(trash.is_empty());
}

#[test]
fn leftovers_of_an_unreadable_note_stay() {
    let root = tempfile::tempdir().expect("temporary folder");
    put(root.path(), &format!("{ID}.md.a.tt-new"), "mine", 0);
    let target = root.path().join("notes").join(format!("{ID}.md"));
    fs::write(&target, [0xFF, 0xFE, 0x00]).expect("write");

    open(root.path());

    assert_eq!(fs::read(&target).expect("read"), [0xFF, 0xFE, 0x00]);
    assert!(
        root.path()
            .join("notes")
            .join(format!("{ID}.md.a.tt-new"))
            .exists()
    );
}

#[test]
fn a_delete_cannot_bring_a_note_back_through_a_leftover() {
    let root = tempfile::tempdir().expect("temporary folder");
    let store = open(root.path());
    put(root.path(), &format!("{ID}.md"), "text", 0);
    put(root.path(), &format!("{ID}.md.a.tt-bak"), "older", 60);
    let now = ID.parse::<NoteId>().expect("id").created();
    store
        .move_to_trash(ID.parse().expect("id"), now)
        .expect("delete");
    drop(store);

    open(root.path());

    assert_eq!(note(root.path()), None);
}

#[test]
fn a_layout_lost_in_a_swap_comes_back_and_leftovers_go() {
    let root = tempfile::tempdir().expect("temporary folder");
    let layout = root.path().join("notes-layout.toml");
    fs::write(
        root.path().join("notes-layout.toml.a.tt-new"),
        "all_hidden = true\n",
    )
    .expect("write");
    fs::write(root.path().join("notes-layout.toml.b.tt-tmp"), "all_").expect("write");

    open(root.path());

    assert_eq!(
        fs::read_to_string(&layout).expect("read"),
        "all_hidden = true\n"
    );
    let left = fs::read_dir(root.path())
        .expect("read")
        .filter(|e| e.as_ref().expect("entry").path().is_file())
        .count();
    assert_eq!(left, 1);
}

#[test]
fn system_errors_are_told_apart() {
    let kind = |code| IoFailure::from(io::Error::from_raw_os_error(code));

    assert_eq!(kind(112), IoFailure::DiskFull);
    assert_eq!(kind(39), IoFailure::DiskFull);
    assert_eq!(kind(32), IoFailure::Locked);
    assert_eq!(kind(1175), IoFailure::Locked);
    assert_eq!(kind(5), IoFailure::Denied);
    assert_eq!(kind(19), IoFailure::Denied);
}

#[test]
fn another_programs_version_is_not_left_as_a_backup_when_trash_is_unavailable() {
    let root = tempfile::tempdir().expect("temporary folder");
    let store = open(root.path());
    put(root.path(), &format!("{ID}.md"), "from outside", 0);
    let trash = root.path().join("notes").join("trash");
    fs::remove_dir_all(&trash).expect("remove");
    fs::write(&trash, "not a folder").expect("block");
    let id: NoteId = ID.parse().expect("id");
    let path = root.path().join("notes").join(format!("{ID}.md"));

    // The file changed just before the swap: the base is not what it holds.
    let base = Some(Stamp::of("what was read"));
    store.write(id, &path, b"newer", base).expect("write");
    fs::remove_file(&trash).expect("unblock");
    let store = open(root.path());

    let kept = store.trash().expect("trash");
    assert!(matches!(
        &kept[..],
        [Entry { state: EntryState::Readable { body, .. }, .. }] if body == "from outside"
    ));
}
