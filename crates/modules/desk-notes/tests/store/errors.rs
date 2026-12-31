//! Files and folders that refuse: nothing is lost and the reason has a type.

use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::process::Command;

use desk_notes::store::{Disk, EntryState, IoFailure, SaveError, Store, StoreError};

use crate::support::{Fixture, ID, date, document, id};

const SHARE_NOTHING: u32 = 0;
const SHARE_READ: u32 = 1;

#[test]
fn a_locked_file_is_listed_as_unreadable_and_left_alone() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("kept"), None)
        .expect("save");
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_NOTHING)
        .open(fixture.file())
        .expect("lock");

    let listed = fixture.store.list().expect("list");
    assert!(matches!(listed[0].state, EntryState::Unreadable));
    assert_eq!(fixture.store.check(id(), &stamp), Disk::Unreadable);
    assert_eq!(
        fixture.store.load(id()).err(),
        Some(StoreError::Io(IoFailure::Locked))
    );
    assert_eq!(
        fixture.store.save(id(), &document("new"), Some(stamp)),
        Err(SaveError::Io(IoFailure::Locked))
    );
    drop(lock);
    assert_eq!(fixture.read(), "kept");
}

#[test]
fn a_file_that_cannot_be_replaced_keeps_the_old_text_and_saves_later() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("old"), None)
        .expect("save");
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ)
        .open(fixture.file())
        .expect("lock");

    let refused = fixture.store.save(id(), &document("new"), Some(stamp));

    assert!(matches!(refused, Err(SaveError::Io(_))), "{refused:?}");
    assert_eq!(fixture.read(), "old");
    assert_eq!(fixture.names().len(), 1);
    drop(lock);
    fixture
        .store
        .save(id(), &document("new"), Some(stamp))
        .expect("save");
    assert_eq!(fixture.read(), "new");
}

#[test]
fn a_read_only_file_is_denied() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("old"), None)
        .expect("save");
    let set_read_only = |on: bool| {
        let mut permissions = fs::metadata(fixture.file())
            .expect("metadata")
            .permissions();
        permissions.set_readonly(on);
        fs::set_permissions(fixture.file(), permissions).expect("permissions");
    };
    set_read_only(true);

    let refused = fixture.store.save(id(), &document("new"), Some(stamp));
    set_read_only(false);

    assert_eq!(refused, Err(SaveError::Io(IoFailure::Denied)));
    assert_eq!(fixture.read(), "old");
    assert_eq!(fixture.names().len(), 1);
}

/// Denies or allows again the creation of files in a folder of ours.
fn deny_new_files(folder: &Path, deny: bool) {
    let mut command = Command::new("icacls");
    command.arg(folder);
    // S-1-1-0 is Everyone, whatever the language of Windows.
    if deny {
        command.args(["/deny", "*S-1-1-0:(WD,AD)"]);
    } else {
        command.args(["/remove:d", "*S-1-1-0"]);
    }
    assert!(command.output().expect("icacls").status.success());
}

#[test]
fn a_read_only_folder_is_denied_and_nothing_changes() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("old"), None)
        .expect("save");
    deny_new_files(&fixture.paths.notes_dir(), true);

    let changed = fixture.store.save(id(), &document("new"), Some(stamp));
    let deleted = fixture.store.move_to_trash(id(), date(12, 26));
    let reopened = Store::open(&fixture.paths).map(|_| ());
    deny_new_files(&fixture.paths.notes_dir(), false);

    assert_eq!(changed, Err(SaveError::Io(IoFailure::Denied)));
    assert_eq!(deleted, Err(StoreError::Io(IoFailure::Denied)));
    assert_eq!(reopened, Ok(()));
    assert_eq!(fixture.read(), "old");
    assert_eq!(fixture.names().len(), 1);
}

#[test]
fn bytes_that_are_not_text_and_folders_stay_as_they_are() {
    let fixture = Fixture::new();
    let folder = fixture.paths.notes_dir().join("20261226-101500-00bb.md");
    fs::create_dir(&folder).expect("folder");
    fs::write(fixture.file(), [0xC3, 0x28]).expect("write");

    let store = Store::open(&fixture.paths).expect("open");
    let listed = store.list().expect("list");

    assert_eq!(listed.len(), 2);
    assert!(
        listed
            .iter()
            .all(|e| matches!(e.state, EntryState::Unreadable))
    );
    assert_eq!(store.load(id()).err(), Some(StoreError::Unreadable));
    assert_eq!(
        store.save(id(), &document("x"), None),
        Err(SaveError::Conflict)
    );
    assert_eq!(store.remove(id()), Err(StoreError::Unreadable));
    assert_eq!(fs::read(fixture.file()).expect("read"), [0xC3, 0x28]);
    assert!(folder.is_dir());
}

#[test]
fn foreign_names_are_ignored_and_never_removed() {
    let fixture = Fixture::new();
    let names = [
        "readme.md".to_owned(),
        "20261226-101500-00aa.txt".to_owned(),
        "notes.md.a.tt-tmp".to_owned(),
        format!("{ID}.md.bak"),
        format!("{ID}.md~"),
    ];
    for name in &names {
        fs::write(fixture.paths.notes_dir().join(name), "foreign").expect("write");
    }

    let store = Store::open(&fixture.paths).expect("open");

    assert!(store.list().expect("list").is_empty());
    assert_eq!(fixture.names().len(), names.len());
}

/// A junction needs no privilege, unlike a symbolic link.
fn junction(link: &Path, target: &Path) {
    let status = Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([link, target])
        .output()
        .expect("mklink");
    assert!(status.status.success());
}

#[test]
fn links_are_not_followed() {
    let fixture = Fixture::new();
    let outside = fixture.root.path().join("outside");
    fs::create_dir(&outside).expect("folder");
    fs::write(outside.join(format!("{ID}.md")), "not ours").expect("write");
    fixture
        .store
        .save(id(), &document("mine"), None)
        .expect("save");
    fs::remove_dir(fixture.paths.notes_trash_dir()).expect("remove");
    junction(&fixture.paths.notes_trash_dir(), &outside);

    let store = Store::open(&fixture.paths).expect("open");

    assert_eq!(store.trash().err(), Some(StoreError::Unreadable));
    assert!(store.move_to_trash(id(), date(12, 26)).is_err());
    assert!(store.delete_forever(id()).is_err());
    assert!(store.purge(1, date(12, 26)).is_err());
    assert_eq!(fixture.read(), "mine");
    let kept = fs::read_to_string(outside.join(format!("{ID}.md"))).expect("read");
    assert_eq!(kept, "not ours");
    fs::remove_dir(fixture.paths.notes_trash_dir()).expect("remove the junction");
}
