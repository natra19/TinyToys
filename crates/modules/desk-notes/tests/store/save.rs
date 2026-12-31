use std::fs::{self, File};

use desk_notes::store::{Disk, EntryState, SaveError, StoreError};

use crate::support::{Fixture, ID, document, id};

#[test]
fn a_note_is_saved_loaded_and_listed() {
    let fixture = Fixture::new();

    let stamp = fixture
        .store
        .save(id(), &document("# Ghi chú\r\n- [ ] việc"), None)
        .expect("save");
    let loaded = fixture.store.load(id()).expect("load");
    let listed = fixture.store.list().expect("list");

    assert_eq!(loaded.stamp, stamp);
    assert_eq!(loaded.document.body, "# Ghi chú\r\n- [ ] việc");
    assert_eq!(fixture.store.check(id(), &stamp), Disk::Same);
    assert_eq!(listed.len(), 1);
    assert!(matches!(
        &listed[0].state,
        EntryState::Readable { summary, .. } if summary.title == "Ghi chú"
    ));
    assert_eq!(fixture.names(), [format!("{ID}.md")]);
}

#[test]
fn open_load_and_save_keep_the_file_byte_for_byte() {
    let fixture = Fixture::new();
    let text = "\u{FEFF}---\ncolor: sage\nmine: kept\n---\nbody\r\nmixed\n";
    fixture.write(text);

    let loaded = fixture.store.load(id()).expect("load");
    fixture
        .store
        .save(id(), &loaded.document, Some(loaded.stamp))
        .expect("save");

    assert_eq!(fixture.read(), text);
}

#[test]
fn an_edit_elsewhere_is_seen_even_with_the_same_size_and_time() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("aaaa"), None)
        .expect("save");
    let before = fs::metadata(fixture.file())
        .and_then(|m| m.modified())
        .expect("time");

    fixture.write("bbbb");
    File::options()
        .write(true)
        .open(fixture.file())
        .and_then(|f| f.set_modified(before))
        .expect("restore the time");

    assert_eq!(fixture.store.check(id(), &stamp), Disk::Changed);
    assert_eq!(
        fixture.store.save(id(), &document("mine"), Some(stamp)),
        Err(SaveError::Conflict)
    );
    assert_eq!(fixture.read(), "bbbb");
    assert_eq!(fixture.names().len(), 1);
}

#[test]
fn a_touched_file_is_unchanged() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("text"), None)
        .expect("save");

    fixture.write("text");

    assert_eq!(fixture.store.check(id(), &stamp), Disk::Same);
}

#[test]
fn a_new_note_never_overwrites_and_a_deleted_one_is_reported() {
    let fixture = Fixture::new();
    let stamp = fixture
        .store
        .save(id(), &document("first"), None)
        .expect("save");

    assert_eq!(
        fixture.store.save(id(), &document("second"), None),
        Err(SaveError::Conflict)
    );
    fs::remove_file(fixture.file()).expect("delete");

    assert_eq!(fixture.store.check(id(), &stamp), Disk::Missing);
    assert_eq!(
        fixture.store.save(id(), &document("second"), Some(stamp)),
        Err(SaveError::Missing)
    );
    assert_eq!(fixture.store.load(id()).err(), Some(StoreError::NotFound));
    fixture
        .store
        .save(id(), &document("second"), None)
        .expect("save again");
    assert_eq!(fixture.read(), "second");
}
