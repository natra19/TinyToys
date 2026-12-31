use std::fs;
use std::path::PathBuf;

use desk_notes::store::Store;
use tempfile::TempDir;
use tt_core::AppPaths;
use tt_core::convert::LocalTime;
use tt_core::notes::{Document, NoteId};
use tt_core::paths::Environment;

pub const ID: &str = "20261226-101500-00aa";

pub struct Fixture {
    pub root: TempDir,
    pub paths: AppPaths,
    pub store: Store,
}

impl Fixture {
    pub fn new() -> Self {
        let root = tempfile::tempdir().expect("temporary folder");
        let paths = paths(root.path().into());
        let store = Store::open(&paths).expect("open");
        Fixture { root, paths, store }
    }

    pub fn file(&self) -> PathBuf {
        self.paths.notes_dir().join(format!("{ID}.md"))
    }

    pub fn write(&self, text: &str) {
        fs::write(self.file(), text).expect("write");
    }

    pub fn read(&self) -> String {
        fs::read_to_string(self.file()).expect("read")
    }

    /// Names in the notes folder, without the trash folder.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.paths.notes_dir())
            .expect("read folder")
            .map(|e| e.expect("entry").file_name().into_string().expect("name"))
            .filter(|name| name != "trash")
            .collect();
        names.sort();
        names
    }
}

pub fn paths(root: PathBuf) -> AppPaths {
    let environment = Environment {
        data_dir: Some(root.into()),
        ..Environment::default()
    };
    AppPaths::resolve(&environment).expect("paths")
}

pub fn id() -> NoteId {
    ID.parse().expect("id")
}

pub fn document(body: &str) -> Document {
    Document {
        body: body.to_owned(),
        ..Document::default()
    }
}

pub fn date(month: u8, day: u8) -> LocalTime {
    LocalTime {
        year: 2026,
        month,
        day,
        hour: 12,
        minute: 0,
        second: 0,
    }
}
