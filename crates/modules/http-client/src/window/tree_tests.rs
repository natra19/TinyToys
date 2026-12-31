//! Making, saving and changing files through the window, on a temporary folder.

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use slint::Model;
use tt_http::model::Request;
use tt_http::store::{CollectionDir, RelPath};

use super::trust_tests::put;
use crate::module::tests::Setup;

pub(super) struct Made {
    pub(super) setup: Setup,
    documents: tempfile::TempDir,
}

impl Made {
    /// `New collection`, then the request in the tab saved into it as `One`.
    pub(super) fn new() -> Self {
        let made = Self {
            setup: Setup::opened(),
            documents: tempfile::tempdir().expect("folder"),
        };
        *made.setup.desktop.documents.borrow_mut() = Some(made.documents.path().into());
        made.setup.act("new-collection", 0);
        made.setup.edit("form-name", "Shop");
        made.setup.act("form-ok", 0);
        made.setup.edit("url", "http://a.test/one");
        made.setup.act("save", 0);
        made.setup.edit("form-name", "One");
        made.setup.act("form-ok", 0);
        made
    }

    pub(super) fn root(&self) -> PathBuf {
        let folder = self.documents.path().join("TinyToys HTTP");
        let mut entries = std::fs::read_dir(folder).expect("collections");
        entries.next().expect("one").expect("entry").path()
    }

    pub(super) fn files(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(self.root())
            .expect("root")
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|name| name != "collection.toml")
            .collect();
        names.sort();
        names
    }

    pub(super) fn names(&self) -> Vec<String> {
        self.setup
            .data(|d| d.get_tree().iter().map(|row| row.name.into()).collect())
    }

    pub(super) fn select(&self, name: &str) {
        let at = self.names().iter().position(|n| n == name).expect("a row");
        self.setup
            .act("tree-click", i32::try_from(at).expect("small"));
    }

    pub(super) fn read(&self, file: &str) -> Request {
        let dir = CollectionDir::open(&self.root(), tt_win::atomic_file::move_new).expect("open");
        dir.read::<Request>(&RelPath::parse(file).expect("path"))
            .expect("read")
            .model
    }

    pub(super) fn change_outside(&self, url: &str) {
        let dir = CollectionDir::open(&self.root(), tt_win::atomic_file::move_new).expect("open");
        let file = RelPath::parse("one.toml").expect("path");
        let mut model = self.read("one.toml");
        url.clone_into(&mut model.url);
        put(&dir, &file, &model);
    }
}

#[test]
fn a_new_request_is_saved_and_saved_again() {
    let made = Made::new();
    assert_eq!(made.files(), ["one.toml"]);
    assert_eq!(made.names(), ["Shop", "One"]);
    made.setup.edit("url", "http://a.test/two");
    assert!(
        made.setup
            .data(|d| d.get_tabs().row_data(0).expect("tab").unsaved)
    );
    made.setup.act("save", 0);
    assert_eq!(made.read("one.toml").url, "http://a.test/two");
    assert!(
        !made
            .setup
            .data(|d| d.get_tabs().row_data(0).expect("tab").unsaved)
    );
}

#[test]
fn a_file_changed_outside_is_not_overwritten_without_an_answer() {
    let made = Made::new();
    made.setup.edit("url", "http://a.test/mine");
    made.change_outside("http://a.test/theirs");
    made.setup.act("save", 0);
    assert_eq!(made.setup.data(|d| d.get_dialog()), 5);
    made.setup.act("question", -1);
    assert_eq!(made.read("one.toml").url, "http://a.test/theirs");
    // overwrite
    made.setup.act("save", 0);
    made.setup.act("question", 1);
    assert_eq!(made.read("one.toml").url, "http://a.test/mine");
}

#[test]
fn rename_duplicate_move_and_delete() {
    let made = Made::new();
    made.select("One");
    made.setup.act("tree-key", 1);
    assert_eq!(made.files().len(), 2);

    made.select("Shop");
    let at = 0;
    made.setup.act("tree-menu", at);
    made.setup.act("menu-pick", 1);
    made.setup.edit("form-name", "Box");
    made.setup.act("form-ok", 0);
    assert!(made.root().join("box").is_dir());

    made.select("One");
    made.setup.act("tree-key", 2);
    made.setup.act("form-ok", 0);
    assert!(made.root().join("box").join("one.toml").is_file());

    made.select("Box");
    made.setup.act("tree-key", 5);
    made.setup.act("question", -1);
    assert!(made.root().join("box").is_dir(), "Esc keeps it");
    made.setup.act("tree-key", 5);
    made.setup.act("question", 0);
    assert!(!made.root().join("box").exists());
    assert_eq!(
        made.setup.desktop.bin.recycled.lock().expect("bin").len(),
        1
    );
}

#[test]
fn without_a_recycle_bin_deleting_asks_twice() {
    let made = Made::new();
    made.setup.desktop.bin.refuse.store(true, Ordering::SeqCst);
    made.select("One");
    made.setup.act("tree-key", 5);
    made.setup.act("question", 0);
    assert_eq!(made.files(), ["one.toml"]);
    assert_eq!(made.setup.data(|d| d.get_dialog()), 5);
    made.setup.act("question", 0);
    assert!(made.files().is_empty());
}

#[test]
fn a_literal_token_is_not_written_into_the_file() {
    let made = Made::new();
    made.setup.act("auth-kind", 3);
    made.setup.edit("auth-secret", "hunter2");
    made.setup.act("save", 0);
    let text = std::fs::read_to_string(made.root().join("one.toml")).expect("file");
    assert!(!text.contains("hunter2"), "{text}");
    assert_eq!(made.setup.data(|d| d.get_auth_secret()), "hunter2");
}

#[test]
fn settings_can_withdraw_what_is_kept() {
    use tt_core::Module;
    let mut made = Made::new();
    made.setup.act("auth-kind", 3);
    made.setup.edit("auth-secret", "hunter2");
    made.setup.act("save", 0);
    made.setup.module.on_action(crate::module::FORGET_SECRETS);
    made.setup.settle();
    assert_eq!(made.setup.data(|d| d.get_auth_secret()), "");
}
