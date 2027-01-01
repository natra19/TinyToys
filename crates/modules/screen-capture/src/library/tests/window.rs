//! The window on a fake disk, in the headless testing backend.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use i_slint_backend_testing::ElementQuery;
use slint::platform::Key;
use slint::{ComponentHandle, LogicalSize, Model, SharedString};
use tt_core::capture::Rect;
use tt_core::{Appearance, Rgb};

use super::super::items::Folders;
use super::super::window::{Inner, Library, Request, Setup};
use super::{FakeDisk, at, item};
use crate::output::pump;
use crate::shot::Place;

struct Rig {
    library: Library,
    disk: Arc<FakeDisk>,
    asked: Rc<RefCell<Vec<String>>>,
}

fn some() -> Vec<super::Item> {
    vec![
        item("one.png", at(12, 31, 14, 20)),
        item("clip.mp4", at(12, 31, 12, 0)),
        item("move.gif", at(12, 30, 9, 0)),
        item("two.png", at(12, 28, 9, 0)),
    ]
}

fn said(request: Request) -> String {
    let name = |path: &std::path::Path| super::name(path);
    match request {
        Request::Picture { purpose, path, .. } => format!("{purpose:?} {}", name(&path)),
        Request::Trim { path, length, .. } => {
            format!("trim {} {}", name(&path), length.as_secs())
        }
        Request::Gone(paths) => format!("gone {}", super::names_of(&paths)),
        Request::CaptureNow => "capture".to_owned(),
        Request::Settings => "settings".to_owned(),
        Request::Closed => "closed".to_owned(),
    }
}

fn rig(disk: FakeDisk) -> Rig {
    i_slint_backend_testing::init_no_event_loop();
    let disk = Arc::new(disk);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&asked);
    let setup = Setup {
        folders: Folders {
            screenshots: Some(r"C:\fake".into()),
            recordings: Some(r"C:\fake".into()),
        },
        disk: disk.clone(),
        threaded: false,
    };
    let appearance = Appearance {
        dark: false,
        accent: Rgb(0, 95, 184),
        high_contrast: None,
    };
    let library = Library::new(setup, &appearance, move |request| {
        log.borrow_mut().push(said(request));
    })
    .expect("a window");
    library
        .inner()
        .ui
        .window()
        .set_size(LogicalSize::new(980.0, 680.0));
    library
        .show(
            &appearance,
            Place {
                work: Rect::default(),
                dpi: 96,
            },
        )
        .expect("shown");
    let rig = Rig {
        library,
        disk,
        asked,
    };
    rig.settle();
    rig.inner().relayout();
    rig.settle();
    rig
}

impl Rig {
    fn inner(&self) -> &Rc<Inner> {
        self.library.inner()
    }

    fn settle(&self) {
        loop {
            let worked = self
                .inner()
                .worker
                .borrow()
                .as_ref()
                .is_some_and(super::super::worker::Worker::run_waiting);
            pump();
            if !worked {
                return;
            }
        }
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.borrow_mut())
    }

    /// The disk calls since the last look.
    fn done(&self) -> Vec<String> {
        self.settle();
        self.disk.taken()
    }

    fn names(&self) -> Vec<String> {
        let tiles = &self.inner().tiles;
        tiles.iter().map(|t| t.name.to_string()).collect()
    }

    fn menu(&self, index: i32) -> Vec<String> {
        self.inner().open_menu(index, (100.0, 100.0));
        self.inner()
            .ui
            .get_menu_items()
            .iter()
            .filter(|row| !row.separator)
            .map(|row| row.id.to_string())
            .collect()
    }

    fn pick(&self, index: i32, id: &str) {
        self.menu(index);
        self.inner().picked(id);
    }

    fn key(&self, key: impl Into<SharedString>, control: bool, shift: bool) -> bool {
        self.inner().key(&key.into(), control, shift)
    }

    fn selected(&self) -> i32 {
        self.inner().ui.get_selected()
    }

    fn has(&self, id: &str) -> bool {
        ElementQuery::from_root(&self.inner().ui)
            .match_predicate({
                let id = id.to_owned();
                move |e| e.accessible_id().is_some_and(|found| found == id.as_str())
            })
            .find_first()
            .is_some()
    }
}

#[test]
fn the_files_are_listed_with_their_marks() {
    let rig = rig(FakeDisk::with(some()));
    assert_eq!(rig.inner().ui.get_state(), "ready");
    assert_eq!(rig.names(), ["one.png", "clip.mp4", "move.gif", "two.png"]);
    let badges: Vec<String> = rig.inner().tiles.iter().map(|t| t.badge.into()).collect();
    assert_eq!(badges, ["", "0:42", "GIF", ""]);
    let headings: Vec<String> = rig.inner().headings.iter().map(|h| h.text.into()).collect();
    assert_eq!(headings, ["Today", "Yesterday", "28 December 2026"]);
    assert!(rig.has("lib-settings") && rig.has("lib-open-folder"));
}

#[test]
fn a_left_click_opens_what_edits_each_kind() {
    let rig = rig(FakeDisk::with(some()));
    rig.done();
    rig.inner().clicked(0, false, false);
    assert_eq!(rig.done(), ["load one.png"]);
    assert_eq!(rig.asked(), ["Edit one.png"]);
    rig.inner().clicked(1, false, false);
    assert_eq!(rig.asked(), ["trim clip.mp4 42"]);
    rig.inner().clicked(2, false, false);
    assert_eq!(rig.done(), ["open move.gif"]);
}

#[test]
fn each_kind_has_its_menu_and_each_entry_does_its_thing() {
    let rig = rig(FakeDisk::with(some()));
    assert_eq!(
        rig.menu(0),
        [
            "edit",
            "open",
            "copy",
            "copy-path",
            "pin",
            "read",
            "rename",
            "reveal",
            "delete"
        ]
    );
    assert_eq!(
        rig.menu(1),
        [
            "edit",
            "open",
            "copy",
            "copy-path",
            "rename",
            "reveal",
            "delete"
        ]
    );
    assert_eq!(
        rig.menu(2),
        ["open", "copy", "copy-path", "rename", "reveal", "delete"]
    );
    rig.done();
    rig.pick(0, "open");
    assert_eq!(rig.done(), ["open one.png"]);
    rig.pick(0, "copy");
    assert_eq!(rig.done(), ["load one.png", "copy picture one.png"]);
    assert_eq!(rig.inner().ui.get_toast(), "Copied");
    rig.pick(1, "copy");
    assert_eq!(rig.done(), ["copy files clip.mp4"]);
    rig.pick(0, "copy-path");
    assert_eq!(rig.done(), [r"copy text C:\fake\one.png"]);
    rig.pick(0, "reveal");
    assert_eq!(rig.done(), ["reveal one.png"]);
    rig.pick(0, "pin");
    assert_eq!(rig.done(), ["load one.png"]);
    rig.pick(0, "read");
    rig.done();
    assert_eq!(rig.asked(), ["Pin one.png", "Read one.png"]);
    rig.pick(0, "delete");
    assert_eq!(rig.done(), ["recycle one.png"]);
}

#[test]
fn renaming_explains_at_the_field_and_never_overwrites() {
    let rig = rig(FakeDisk::with(some()));
    rig.done();
    rig.pick(0, "rename");
    let ui = &rig.inner().ui;
    assert_eq!(ui.get_rename_text(), "one");
    assert_eq!(ui.get_rename_extension(), ".png");
    rig.inner().rename("a/b");
    assert!(ui.get_rename_error().contains("can\u{2019}t contain"));
    assert!(rig.done().is_empty());
    rig.inner().rename("two");
    assert_eq!(rig.done(), ["rename one.png to two.png"]);
    assert_eq!(
        ui.get_rename_error(),
        "A file with this name is already there."
    );
    assert!(rig.names().contains(&"one.png".to_owned()));
    rig.inner().rename("three");
    rig.done();
    assert_eq!(rig.names()[0], "three.png");
    assert_eq!(rig.asked(), ["gone one.png"]);
    assert!(rig.inner().state.borrow().renaming.is_none());
}

#[test]
fn one_file_is_recycled_without_a_question_and_several_after_one() {
    let rig = rig(FakeDisk::with(some()));
    rig.done();
    rig.inner().clicked(0, false, false);
    rig.done();
    rig.asked();
    assert!(rig.key(Key::Delete, false, false));
    assert_eq!(rig.done(), ["recycle one.png"]);
    assert_eq!(rig.inner().ui.get_toast(), "Moved to the Recycle Bin.");
    assert_eq!(rig.names(), ["clip.mp4", "move.gif", "two.png"]);
    assert_eq!(rig.asked(), ["gone one.png"]);

    rig.inner().check(0, false);
    rig.inner().clicked(2, false, false);
    assert_eq!(rig.selected(), 2);
    rig.inner().delete();
    assert!(rig.done().is_empty());
    assert_eq!(
        rig.inner().ui.get_confirm_title(),
        "Move 2 files to the Recycle Bin?"
    );
    rig.inner().confirmed();
    assert_eq!(rig.done(), ["recycle clip.mp4", "recycle two.png"]);
    assert_eq!(rig.names(), ["move.gif"]);
}

#[test]
fn a_file_the_bin_cannot_take_is_asked_about_and_a_refusal_keeps_it() {
    let disk = FakeDisk::with(some());
    disk.cannot.lock().expect("list").push("one.png".into());
    disk.refuses.lock().expect("list").push("two.png".into());
    let rig = rig(disk);
    rig.done();
    rig.pick(0, "delete");
    assert_eq!(rig.done(), ["recycle one.png"]);
    assert_eq!(
        rig.inner().ui.get_confirm_title(),
        "Delete the file for good?"
    );
    rig.inner().cancelled();
    assert!(rig.done().is_empty());
    assert_eq!(rig.names().len(), 4);
    rig.pick(0, "delete");
    rig.done();
    rig.inner().confirmed();
    assert_eq!(rig.done(), ["delete for good one.png"]);
    rig.pick(2, "delete");
    assert_eq!(rig.done(), ["recycle two.png"]);
    assert_eq!(
        rig.inner().ui.get_toast(),
        "Couldn\u{2019}t delete the file."
    );
    assert!(rig.names().contains(&"two.png".to_owned()));
}

#[test]
fn mouse_and_keyboard_select() {
    let rig = rig(FakeDisk::with(some()));
    rig.done();
    rig.inner().clicked(0, true, false);
    rig.inner().clicked(2, false, true);
    assert_eq!(rig.selected(), 3);
    assert!(rig.has("lib-selection-bar"));
    assert_eq!(rig.inner().ui.get_selected_text(), "3 selected");
    // a plain click selects too while something is selected
    rig.inner().clicked(3, false, false);
    assert_eq!(rig.selected(), 4);
    assert_eq!(
        rig.menu(3),
        ["copy", "copy-path", "delete"],
        "the menu acts on the selection"
    );
    rig.inner().picked("copy");
    assert_eq!(
        rig.done(),
        ["copy files one.png, clip.mp4, move.gif, two.png"]
    );
    assert!(rig.key(Key::Escape, false, false));
    assert_eq!(rig.selected(), 0);

    assert!(rig.key("a", true, false));
    assert_eq!(rig.selected(), 4);
    rig.key(Key::Escape, false, false);
    rig.key(Key::Home, false, false);
    rig.key(Key::RightArrow, false, true);
    assert_eq!(rig.selected(), 2);
    rig.key(Key::Escape, false, false);
    rig.key(Key::End, false, false);
    rig.key(" ", false, false);
    assert_eq!(rig.selected(), 1);
    rig.key("c", true, false);
    assert_eq!(rig.done(), ["load two.png", "copy picture two.png"]);
    rig.key(Key::Return, false, false);
    rig.done();
    assert_eq!(rig.asked(), ["Edit two.png"]);
}

#[test]
fn a_search_that_finds_nothing_and_escape_step_by_step() {
    let rig = rig(FakeDisk::with(some()));
    rig.inner().search("nothing");
    assert_eq!(rig.inner().ui.get_state(), "no-result");
    rig.key(Key::Escape, false, false);
    assert_eq!(rig.inner().ui.get_state(), "ready");
    assert!(rig.asked().is_empty());
    rig.key(Key::Escape, false, false);
    assert_eq!(rig.asked(), ["closed"]);
}

#[test]
fn no_files_is_said() {
    let empty = rig(FakeDisk::default());
    assert_eq!(empty.inner().ui.get_state(), "empty");
    assert!(empty.has("lib-capture-now"));
}

#[test]
fn folders_that_cannot_be_read_are_said() {
    let disk = FakeDisk::default();
    *disk.unreadable.lock().expect("count") = 2;
    let unreadable = rig(disk);
    assert_eq!(unreadable.inner().ui.get_state(), "unreadable");
}

#[test]
fn only_the_rows_in_view_are_built_and_an_answer_for_an_old_read_is_dropped() {
    let many = (0..3000)
        .map(|i| item(&format!("shot {i:04}.png"), at(12, 31, 12, 0)))
        .collect();
    let rig = rig(FakeDisk::with(many));
    let built = rig.inner().tiles.row_count();
    assert!((1..60).contains(&built), "{built}");
    assert!(rig.key(Key::End, false, false));
    assert!(rig.names().contains(&"shot 2999.png".to_owned()));
    assert!(rig.inner().tiles.row_count() < 60);

    // a read that a later one overtakes
    rig.disk.items.lock().expect("items").clear();
    rig.inner().rescan();
    rig.inner().state.borrow_mut().generation += 1;
    rig.settle();
    assert!(!rig.names().is_empty());
}

#[test]
fn a_closed_window_takes_no_answer() {
    let rig = rig(FakeDisk::with(some()));
    rig.done();
    rig.inner().clicked(0, false, false);
    // read, but not yet delivered when the window closes
    assert!(
        rig.inner()
            .worker
            .borrow()
            .as_ref()
            .expect("a worker")
            .run_waiting()
    );
    let Rig { library, asked, .. } = rig;
    assert!(library.close().is_none(), "no thread in tests");
    pump();
    assert!(asked.borrow().is_empty());
}
