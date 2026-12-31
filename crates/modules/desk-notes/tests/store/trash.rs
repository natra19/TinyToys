use std::fs;

use desk_notes::store::{EntryState, Store, StoreError};

use crate::support::{Fixture, ID, date, document, id};

const NOTE: &str =
    "---\r\ncreated: 2026-12-26T10:15:00\r\ncolor: sage\r\nmine: kept\r\n---\r\ntext";

#[test]
fn delete_and_restore_keep_content_and_settings() {
    let fixture = Fixture::new();
    fixture.write(NOTE);

    let trashed = fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");

    assert_eq!(trashed, id());
    assert!(fixture.names().is_empty());
    let listed = fixture.store.trash().expect("trash");
    assert!(matches!(
        &listed[0].state,
        EntryState::Readable { meta, body, .. }
            if meta.deleted == Some(date(12, 26)) && body == "text"
    ));

    assert_eq!(fixture.store.restore(trashed), Ok(id()));
    assert_eq!(fixture.read(), NOTE);
    assert!(fixture.store.trash().expect("trash").is_empty());
}

#[test]
fn a_taken_id_gets_another_one_on_the_way_in_and_out() {
    let fixture = Fixture::new();
    fixture.write("first");
    fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");
    fixture.write("second");

    let restored = fixture.store.restore(id()).expect("restore");

    assert_ne!(restored, id());
    assert_eq!(restored.created(), id().created());
    assert_eq!(fixture.read(), "second");
    let body = fixture.store.load(restored).expect("load").document.body;
    assert_eq!(body, "first");

    fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");
    fixture.write("third");
    let trashed = fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");
    assert_ne!(trashed, id());
    assert_eq!(fixture.store.trash().expect("trash").len(), 2);
}

#[test]
fn purge_goes_by_the_deletion_time() {
    let fixture = Fixture::new();
    fixture.write("text");
    fixture
        .store
        .move_to_trash(id(), date(11, 1))
        .expect("delete");
    let count = || fixture.store.trash().expect("trash").len();

    // The clock went back, or stands exactly at the limit.
    assert_eq!(fixture.store.purge(30, date(10, 1)), Ok(0));
    assert_eq!(fixture.store.purge(30, date(12, 1)), Ok(0));
    assert_eq!(count(), 1);
    assert_eq!(fixture.store.purge(30, date(12, 2)), Ok(1));
    assert_eq!(count(), 0);
}

#[test]
fn purge_leaves_notes_without_a_time_and_unreadable_files() {
    let fixture = Fixture::new();
    let trash = fixture.paths.notes_trash_dir();
    fs::write(trash.join(format!("{ID}.md")), "no time").expect("write");
    fs::write(trash.join("20260101-000000-0000.md"), [0xFF]).expect("write");

    assert_eq!(fixture.store.purge(1, date(12, 26)), Ok(0));
    assert_eq!(fixture.store.trash().expect("trash").len(), 2);
}

#[test]
fn delete_forever_only_touches_trash() {
    let fixture = Fixture::new();
    fixture.write("text");

    assert_eq!(
        fixture.store.delete_forever(id()),
        Err(StoreError::NotFound)
    );
    fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");
    assert_eq!(fixture.store.delete_forever(id()), Ok(()));
    assert!(fixture.store.trash().expect("trash").is_empty());
    assert_eq!(fixture.store.restore(id()), Err(StoreError::NotFound));
}

#[test]
fn only_a_blank_note_is_removed_without_trace() {
    let fixture = Fixture::new();
    fixture
        .store
        .save(id(), &document("text"), None)
        .expect("save");
    assert_eq!(fixture.store.remove(id()), Err(StoreError::NotEmpty));

    fixture.write("---\ncolor: clay\n---\n  \n");
    assert_eq!(fixture.store.remove(id()), Ok(()));
    assert!(fixture.names().is_empty());
    assert!(fixture.store.trash().expect("trash").is_empty());
    assert_eq!(fixture.store.remove(id()), Ok(()));
}

#[test]
fn an_interrupted_delete_is_finished_at_open() {
    let fixture = Fixture::new();
    fixture.write("---\ndeleted: 2026-12-26T12:00:00\n---\ntext");

    let store = Store::open(&fixture.paths).expect("open");

    assert!(fixture.names().is_empty());
    assert_eq!(store.trash().expect("trash").len(), 1);
}

#[test]
fn a_file_that_is_not_text_is_moved_untouched() {
    let fixture = Fixture::new();
    fs::write(fixture.file(), [0xFF, 0x00]).expect("write");

    fixture
        .store
        .move_to_trash(id(), date(12, 26))
        .expect("delete");
    fixture.store.restore(id()).expect("restore");

    assert_eq!(fs::read(fixture.file()).expect("read"), [0xFF, 0x00]);
}
