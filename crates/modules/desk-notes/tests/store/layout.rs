use std::fs::{self, OpenOptions};
use std::os::windows::fs::OpenOptionsExt;

use desk_notes::store::{IoFailure, Layout, NoteState, StoreError};
use tt_core::notes::place::Stored;

use crate::support::{Fixture, document, id};

fn sample() -> Layout {
    let state = NoteState {
        open: true,
        pinned: true,
        rolled: false,
        position: Some(Stored {
            monitor: r"\\?\DISPLAY#ABC1234#5&1&0&UID1#{guid}".into(),
            dpi: 144,
            x: -10,
            y: 20,
            width: 280,
            height: 240,
        }),
    };
    Layout {
        all_hidden: true,
        notes: [(id(), state)].into(),
    }
}

#[test]
fn the_layout_comes_back_and_loses_unknown_notes_only_on_save() {
    let fixture = Fixture::new();
    assert_eq!(fixture.store.load_layout(), Ok(Layout::default()));
    fixture
        .store
        .save(id(), &document("x"), None)
        .expect("save");
    let mut layout = sample();
    layout.notes.insert(
        "20260101-000000-0000".parse().expect("id"),
        NoteState::default(),
    );

    fixture.store.save_layout(&layout).expect("save");
    fixture.store.save_layout(&layout).expect("save again");
    assert_eq!(fixture.store.load_layout(), Ok(sample()));

    fs::remove_file(fixture.file()).expect("delete");
    assert_eq!(fixture.store.load_layout(), Ok(sample()));
}

#[test]
fn a_damaged_layout_is_set_aside_and_notes_stay() {
    let fixture = Fixture::new();
    fixture
        .store
        .save(id(), &document("x"), None)
        .expect("save");
    let file = fixture.paths.notes_layout_file();
    for damage in [&b"not = [toml"[..], &[0xFF, 0xFE]] {
        fs::write(&file, damage).expect("write");

        assert_eq!(fixture.store.load_layout(), Ok(Layout::default()));
        assert!(!file.exists());
    }
    let aside = |n: u32| {
        let mut name = file.clone().into_os_string();
        name.push(format!(".damaged-{n}"));
        fs::read(name).expect("kept aside")
    };
    assert_eq!(aside(1), b"not = [toml");
    assert_eq!(aside(2), [0xFF, 0xFE]);
    assert_eq!(fixture.store.list().expect("list").len(), 1);
}

#[test]
fn a_locked_layout_is_an_error_and_is_kept() {
    let fixture = Fixture::new();
    fixture
        .store
        .save(id(), &document("x"), None)
        .expect("save");
    fixture.store.save_layout(&sample()).expect("save");
    let lock = OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(fixture.paths.notes_layout_file())
        .expect("lock");
    let locked = Err(StoreError::Io(IoFailure::Locked));

    assert_eq!(fixture.store.load_layout(), locked);
    assert!(fixture.store.save_layout(&Layout::default()).is_err());
    drop(lock);
    assert_eq!(fixture.store.load_layout(), Ok(sample()));
}
