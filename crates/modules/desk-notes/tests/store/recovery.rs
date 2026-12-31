use std::fs;
use std::path::Path;

use desk_notes::store::{Store, recovery_folder, write_recovery};
use tt_core::notes::Document;

use crate::support::*;

/// The bodies of the files in `folder`, sorted.
fn bodies(folder: &Path) -> Vec<String> {
    let mut bodies: Vec<String> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|e| e.expect("entry").path())
        .filter(|p| p.is_file())
        .map(|p| Document::parse(&fs::read_to_string(p).expect("read")).body)
        .collect();
    bodies.sort();
    bodies
}

#[test]
fn a_later_recovery_copy_never_replaces_an_earlier_one() {
    let fixture = Fixture::new();
    let folder = recovery_folder(&fixture.paths);

    for text in ["first session", "second session", "second session"] {
        write_recovery(&folder, id(), &document(text)).expect("copy");
    }

    assert_eq!(bodies(&folder), ["first session", "second session"]);
}

#[test]
fn copies_stay_while_the_notes_folder_refuses_them() {
    let fixture = Fixture::new();
    let folder = recovery_folder(&fixture.paths);
    write_recovery(&folder, id(), &document("one")).expect("copy");
    write_recovery(&folder, id(), &document("two")).expect("copy");
    fs::remove_dir_all(fixture.paths.notes_dir()).expect("remove");
    fs::write(fixture.paths.notes_dir(), "not a folder").expect("block");

    let imported = fixture.store.import_recovery(&folder);

    assert!(imported.received.is_empty());
    assert_eq!(imported.stuck.len(), 2);
    assert_ne!(imported.stuck[0].0, imported.stuck[1].0);
    assert_eq!(bodies(&folder), ["one", "two"]);
}

#[test]
fn a_copy_goes_only_when_a_note_holds_its_text() {
    let fixture = Fixture::new();
    let folder = recovery_folder(&fixture.paths);
    fixture.write("kept text, and more");
    write_recovery(&folder, id(), &document("kept text")).expect("copy");
    write_recovery(&folder, id(), &document("other text")).expect("copy");

    let imported = fixture.store.import_recovery(&folder);

    assert_eq!(imported.received.len(), 1);
    assert!(bodies(&folder).is_empty());
    assert_eq!(
        bodies(&fixture.paths.notes_dir()),
        ["kept text, and more", "other text"]
    );
}

#[test]
fn a_cut_off_recovery_write_is_recovered_too() {
    let fixture = Fixture::new();
    let folder = recovery_folder(&fixture.paths);
    fs::create_dir_all(&folder).expect("folder");
    fs::write(folder.join(format!("{ID}.md.a.tt-new")), "cut off").expect("write");

    let imported = fixture.store.import_recovery(&folder);

    assert_eq!(imported.received.len(), 1);
    assert_eq!(bodies(&fixture.paths.notes_dir()), ["cut off"]);
}

#[test]
fn a_replaced_version_that_cannot_go_to_trash_survives_the_next_start() {
    let fixture = Fixture::new();
    // A backup that the trash could not take at the time of the save.
    fixture.write("newer");
    let kept = fixture.paths.notes_dir().join(format!("{ID}.md.a.tt-new"));
    fs::write(kept, "from outside").expect("write");

    let store = Store::open(&fixture.paths).expect("open");

    assert_eq!(bodies(&fixture.paths.notes_trash_dir()), ["from outside"]);
    assert_eq!(store.load(id()).expect("load").document.body, "newer");
}
