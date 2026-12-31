//! More than one file: nothing is moved before all are written, and a failure says which
//! files are not what they were.

use std::cell::Cell;
use std::fs;
use std::io;
use std::path::PathBuf;

use tt_http::export::ExportFile;

use super::At;
use crate::transfer::export::{self, Done};

fn files(names: [&str; 3]) -> Vec<ExportFile> {
    names
        .iter()
        .map(|name| ExportFile {
            name: (*name).to_owned(),
            bytes: format!("new {name}").into_bytes(),
        })
        .collect()
}

/// `main.json` and `a.json` with old content, and what is to be agreed to.
fn there() -> (tempfile::TempDir, At, Vec<String>) {
    let folder = tempfile::tempdir().expect("folder");
    for name in ["main.json", "a.json"] {
        fs::write(folder.path().join(name), "old").expect("writes");
    }
    let target = At(folder.path().join("main.json"));
    (
        folder,
        target,
        vec!["a.json".to_owned(), "b.json".to_owned()],
    )
}

fn listed(folder: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder.path())
        .expect("folder")
        .map(|entry| entry.expect("entry").file_name().to_string_lossy().into())
        .collect();
    names.sort();
    names
}

fn read(path: PathBuf) -> String {
    fs::read_to_string(path).expect("reads")
}

#[test]
fn a_file_that_cannot_be_written_leaves_every_file_as_it_was() {
    let (folder, target, replace) = there();
    let count = Cell::new(0);
    let failed = export::write_with(
        &target,
        &files(["main.json", "a.json", "b.json"]),
        &replace,
        &|path, bytes| {
            count.set(count.get() + 1);
            if count.get() == 2 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            export::stage(path, bytes)
        },
    )
    .expect_err("fails");
    assert_eq!(
        failed.message,
        "Couldn't save b.json. Files that were there are unchanged."
    );
    assert!(!failed.changed);
    for name in ["main.json", "a.json"] {
        assert_eq!(read(folder.path().join(name)), "old");
    }
    assert_eq!(
        listed(&folder),
        ["a.json", "main.json"],
        "no temporary files"
    );
}

#[test]
fn a_file_that_cannot_be_moved_is_named_with_those_already_replaced() {
    let (folder, target, replace) = there();
    // nothing can be moved over a folder
    fs::create_dir(folder.path().join("b.json")).expect("folder");
    let all = files(["main.json", "a.json", "b.json"]);
    let failed = export::write(&target, &all, &replace).expect_err("fails");
    assert_eq!(
        failed.message,
        "Couldn't save b.json. Already replaced: main.json and a.json."
    );
    assert!(failed.changed);
    assert_eq!(read(folder.path().join("a.json")), "new a.json");
    assert_eq!(listed(&folder), ["a.json", "b.json", "main.json"]);

    fs::remove_dir(folder.path().join("b.json")).expect("removes");
    assert_eq!(export::write(&target, &all, &replace), Ok(Done::Written(3)));
}
