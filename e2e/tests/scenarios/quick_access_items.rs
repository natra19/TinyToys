//! QA-05, QA-07, QA-08 and QA-10: launching, a damaged layout, running marks and the log.

use std::fs;
use std::path::Path;

use e2e::{Desk, Window, notices_of, wait_until};

use crate::common::{VK_ENTER, VK_ESCAPE};
use crate::quick_access_support::{
    FILE, NONE, file_item, front, has_item, launch, layout, open, settings, wait_closed,
};
use crate::window_switcher_support::{Marked, marker, wait_front};

/// A script that leaves `ran.txt` beside itself.
fn script(folder: &Path, name: &str) -> std::path::PathBuf {
    let path = folder.join(format!("{name}.cmd"));
    fs::write(&path, "@echo off\r\necho done>\"%~dp0ran.txt\"\r\n").expect("script");
    path
}

/// Types the item's name so that it is selected, then presses Enter.
#[track_caller]
fn choose(desk: &Desk, popup: &Window, name: &str) {
    popup.type_text(desk, name);
    wait_until("the item selected", || has_item(popup, name));
    popup.press(desk, NONE, VK_ENTER);
}

/// The copies of the layout, newest name last.
fn copies(data: &Path, kind: &str) -> Vec<String> {
    let prefix = format!("{FILE}.{kind}-");
    fs::read_dir(data)
        .expect("data folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .map(|entry| fs::read_to_string(entry.path()).expect("copy"))
        .collect()
}

#[test]
#[ignore = "uses the real desktop"]
fn qa05_a_pinned_script_runs_and_a_deleted_one_can_be_removed_and_restored() {
    let Some(desk) = Desk::acquire("QA-05") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let folder = tempfile::tempdir().expect("folder");
    let path = script(folder.path(), "marker");
    let (_window, other) = front();
    let app = launch(&desk, &settings, &layout(&[file_item("Marker", &path)]));

    let popup = open(&desk, &app, &other);
    choose(&desk, &popup, "Marker");
    wait_closed(&app);
    wait_until("the script to run", || {
        folder.path().join("ran.txt").exists()
    });

    fs::remove_file(&path).expect("delete");
    let popup = open(&desk, &app, &other);
    wait_until("the item marked missing", || {
        has_item(&popup, "target missing")
    });
    popup.press(&desk, NONE, VK_ENTER);
    popup.element("qa-card");
    popup.click(&desk, "qa-card-remove");
    wait_until("the item removed", || !has_item(&popup, "Marker"));
    popup.click(&desk, "qa-undo");
    wait_until("the item back", || has_item(&popup, "Marker"));
}

#[test]
#[ignore = "uses the real desktop"]
fn qa07_an_invalid_layout_is_kept_as_a_copy() {
    let Some(desk) = Desk::acquire("QA-07") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let broken = "version = 1\n[[group]\n";
    let (_window, other) = front();
    let app = launch(&desk, &settings, broken);

    let popup = open(&desk, &app, &other);
    wait_until("the notice", || {
        notices_of(app.pid())
            .iter()
            .any(|notice| notice.shows("was invalid"))
    });
    popup.element("qa-invite-add");
    assert_eq!(copies(app.data_dir(), "bad"), [broken]);
    // made again from a Start with nothing pinned
    wait_until("the new layout", || {
        fs::read_to_string(app.data_dir().join(FILE)).is_ok_and(|text| text == "version = 1\n")
    });
}

#[test]
#[ignore = "uses the real desktop"]
fn qa07_a_bad_item_survives_an_edit() {
    let Some(desk) = Desk::acquire("QA-07b") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let folder = tempfile::tempdir().expect("folder");
    let written = layout(&[
        "type = \"gizmo\"\nsetting = 7".to_owned(),
        file_item("Gone", &folder.path().join("gone.cmd")),
    ]);
    let (_window, other) = front();
    let app = launch(&desk, &settings, &written);

    let popup = open(&desk, &app, &other);
    wait_until("the item marked missing", || {
        has_item(&popup, "target missing")
    });
    popup.press(&desk, NONE, VK_ENTER);
    popup.click(&desk, "qa-card-remove");
    wait_until("the layout saved", || {
        fs::read_to_string(app.data_dir().join(FILE)).is_ok_and(|text| !text.contains("gone.cmd"))
    });
    let saved = fs::read_to_string(app.data_dir().join(FILE)).expect("layout");
    assert!(saved.contains("gizmo"), "the bad item was lost");
    assert_eq!(copies(app.data_dir(), "bad"), [written]);
}

#[test]
#[ignore = "uses the real desktop"]
fn qa08_a_running_program_is_marked_and_the_chosen_window_comes_to_the_front() {
    let Some(desk) = Desk::acquire("QA-08") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    // the test windows belong to this binary, started again
    let program = std::env::current_exe().expect("test executable");
    let first = Marked::open(marker("first"));
    let second = Marked::open(marker("second"));
    let (_window, other) = front();
    let app = launch(&desk, &settings, &layout(&[file_item("Program", &program)]));

    let popup = open(&desk, &app, &other);
    wait_until("the running mark", || has_item(&popup, ", running"));
    popup.press(&desk, NONE, VK_ENTER);
    popup.element("qa-card");
    let rows = popup.elements_with_prefix("qa-card-window-");
    // the harness keeps windows of this program too, and no other program may be listed
    let named = |title: &str| rows.iter().filter(|row| row.name().contains(title)).count();
    assert_eq!((named(&first.title), named(&second.title)), (1, 1));
    assert_eq!(named("tt"), rows.len(), "a window of another program");
    let row = rows
        .iter()
        .find(|row| row.name().contains(&first.title))
        .expect("the first test window");
    popup.click_element(&desk, row, "a window of the card");
    wait_closed(&app);
    wait_front(&first);
    assert!(!second.target().is_foreground());
}

#[test]
#[ignore = "uses the real desktop"]
fn qa10_no_name_path_or_filter_text_reaches_the_log() {
    let Some(desk) = Desk::acquire("QA-10") else {
        return;
    };
    let Some(settings) = settings(&desk, "") else {
        return;
    };
    let folder = tempfile::tempdir().expect("folder");
    let path = script(folder.path(), "ttqapathmarker");
    let gone = folder.path().join("ttqagonemarker.cmd");
    let items = [
        file_item("ttqanamemarker", &path),
        file_item("ttqalostmarker", &gone),
    ];
    let (_window, other) = front();
    let mut app = launch(&desk, &settings, &layout(&items));

    let popup = open(&desk, &app, &other);
    choose(&desk, &popup, "ttqanamemarker");
    wait_closed(&app);
    wait_until("the script to run", || {
        folder.path().join("ran.txt").exists()
    });
    let popup = open(&desk, &app, &other);
    choose(&desk, &popup, "ttqalostmarker");
    popup.element("qa-card");
    popup.press(&desk, NONE, VK_ESCAPE);
    popup.press(&desk, NONE, VK_ESCAPE);
    popup.press(&desk, NONE, VK_ESCAPE);
    wait_closed(&app);
    app.kill();

    let log = app.log().to_lowercase();
    assert!(log.contains("quick access opened"), "nothing was logged");
    for marker in [
        "ttqanamemarker",
        "ttqalostmarker",
        "ttqapathmarker",
        "ttqagonemarker",
    ] {
        assert!(!log.contains(marker), "{marker} is in the log");
    }
}
