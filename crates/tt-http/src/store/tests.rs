mod files;
mod hostile;
mod local;
mod ops;
mod review;

use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::files::disk::{FAIL, Step};
use super::local::{LocalError, PathData};
use super::*;
use crate::model::{Auth, Body, Folder, Request, RequestSettings, Row};

pub(crate) fn request(name: &str) -> Request {
    Request {
        format: 1,
        name: name.to_owned(),
        method: "GET".to_owned(),
        url: "https://example.test/a".to_owned(),
        description: String::new(),
        skip_headers: Vec::new(),
        params: Vec::new(),
        headers: Vec::new(),
        auth: Auth::Inherit,
        body: Body::None,
        settings: RequestSettings::default(),
        captures: Vec::new(),
    }
}

pub(crate) fn folder(name: &str) -> Folder {
    Folder {
        format: 1,
        name: name.to_owned(),
        order: Vec::new(),
        auth: Auth::Inherit,
        headers: Vec::new(),
        variables: Vec::new(),
    }
}

pub(crate) fn row(name: &str, value: &str) -> Row {
    Row {
        name: name.to_owned(),
        value: value.to_owned(),
        enabled: true,
    }
}

pub(crate) fn rel(text: &str) -> RelPath {
    RelPath::parse(text).expect("a relative path")
}

pub(crate) const MOVE: MoveNew = tt_win::atomic_file::move_new;

/// For tests that keep nothing on this PC.
pub(crate) struct Nothing;

impl PathData for Nothing {
    fn claim(&mut self, _: &RelPath) -> Result<(), LocalError> {
        Ok(())
    }

    fn moved(&mut self, _: &RelPath, _: &RelPath) -> Result<(), LocalError> {
        Ok(())
    }
}

/// A new collection in its own temporary folder.
pub(crate) fn collection() -> (tempfile::TempDir, CollectionDir) {
    let temporary = tempfile::tempdir().expect("folder");
    let dir = CollectionDir::create(temporary.path(), "Books", [7; 16], MOVE).expect("create");
    (temporary, dir)
}

/// Writes a file by hand, as git or an editor would.
pub(crate) fn put(dir: &CollectionDir, path: &str, text: &str) -> PathBuf {
    let path = rel(path).under(dir.root());
    fs::create_dir_all(path.parent().expect("parent")).expect("folders");
    fs::write(&path, text).expect("write");
    path
}

pub(crate) fn text(dir: &CollectionDir, path: &str) -> String {
    fs::read_to_string(rel(path).under(dir.root())).expect("read")
}

/// Every file and folder below `folder`, temporary files included.
pub(crate) fn listing(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in fs::read_dir(next).expect("read_dir") {
            let path = entry.expect("entry").path();
            if fs::symlink_metadata(&path).expect("metadata").is_dir() {
                pending.push(path.clone());
            }
            let relative = path.strip_prefix(folder).expect("below");
            found.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    found.sort();
    found
}

/// Runs `action` while the write step fails, as a full disk or a crash would.
pub(crate) fn failing<T>(step: Step, passes: u32, action: impl FnOnce() -> T) -> T {
    FAIL.set(Some((step, passes)));
    let result = action();
    FAIL.set(None);
    result
}

#[derive(Default)]
pub(crate) struct Bin {
    pub full: bool,
    pub taken: RefCell<Vec<PathBuf>>,
}

impl RecycleBin for Bin {
    fn recycle(&self, path: &Path) -> io::Result<Recycled> {
        if self.full {
            return Ok(Recycled::NotPossible);
        }
        self.taken.borrow_mut().push(path.to_path_buf());
        if path.is_dir() {
            fs::remove_dir_all(path)?;
        } else {
            fs::remove_file(path)?;
        }
        Ok(Recycled::Recycled)
    }
}
