//! The add picker: searching, adding, Browse, locating, and its worker.

use std::path::PathBuf;

use slint::platform::Key;
use tt_win::shell_items::App;

use super::fake::Setup;
use super::fixtures::{SMALL, mail};
use crate::desktop::Signal;

fn apps() -> Option<Vec<App>> {
    let app = |name: &str| App {
        name: name.to_owned(),
        app_id: format!("Contoso.{name}"),
        exe: None,
    };
    Some(vec![app("Abacus"), app("Mail"), app("Zebra")])
}

fn picking(layout: &str, apps: Option<Vec<App>>) -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(layout));
    setup.desktop.shell.0.lock().expect("fake").apps = apps;
    setup.show();
    setup.click("qa-group-0");
    setup.click("qa-folder-add");
    setup
}

fn asked(setup: &Setup, what: &str) -> usize {
    let disk = setup.desktop.shell.0.lock().expect("fake");
    disk.asked.iter().filter(|a| *a == what).count()
}

#[test]
fn apps_are_read_only_for_the_picker_and_added_rows_say_so() {
    let setup = picking(SMALL, apps());
    assert_eq!(asked(&setup, "apps"), 1);
    assert_eq!(setup.label("qa-picker-row-0"), "Pick a color, Added");
    assert_eq!(setup.label("qa-picker-row-2"), "New note");
}

#[test]
fn typing_then_enter_adds_to_the_group_and_stays_open() {
    let setup = picking(SMALL, apps());
    setup.type_text("zeb");
    assert_eq!(setup.label("qa-picker-row-0"), "Zebra");
    setup.key(Key::Return);
    assert!(setup.find("qa-picker-search").is_some());
    assert_eq!(setup.label("qa-message"), "Added “Zebra” to Tools.");
    assert_eq!(setup.label("qa-picker-row-0"), "Zebra, Added");
    let file = setup.file().expect("a file");
    assert!(file.contains("Contoso.Zebra"));
    // a second Enter adds nothing
    setup.key(Key::Return);
    assert_eq!(setup.label("qa-error"), "Already added.");
    assert_eq!(setup.file(), Some(file));
    setup.click("qa-undo");
    assert!(!setup.file().expect("a file").contains("Zebra"));
}

#[test]
fn up_and_down_move_and_tab_stays_inside() {
    let setup = picking(SMALL, apps());
    setup.key(Key::DownArrow);
    setup.key(Key::DownArrow);
    setup.key(Key::Return);
    assert!(setup.file().expect("a file").contains("new-note"));
    for _ in 0..7 {
        setup.key(Key::Tab);
        assert!(setup.find("qa-picker-search").is_some());
    }
    setup.key(Key::Escape);
    assert!(setup.find("qa-picker-search").is_none());
    assert!(setup.find("qa-folder").is_some(), "back in the folder");
}

#[test]
fn nothing_matching_and_an_unreadable_list_leave_browse() {
    let setup = picking(SMALL, None);
    assert!(
        setup.find("qa-picker-row-0").is_some(),
        "actions still work"
    );
    setup.type_text("qqq");
    assert!(setup.find("qa-picker-row-0").is_none());
    assert!(setup.find("qa-browse-file").is_some());
    assert!(setup.find("qa-browse-folder").is_some());
}

#[test]
fn browse_keeps_the_popup_open_and_pins_the_path() {
    let setup = picking(SMALL, apps());
    setup.click("qa-browse-folder");
    assert!(setup.lines().iter().any(|l| l == "dialog folder=true"));
    setup.signal(Signal::FocusLost);
    assert!(setup.popup.is_open(), "the dialog has the focus");
    let done = setup.desktop.dialog.borrow_mut().take().expect("dialog");
    done(Some(PathBuf::from(r"C:\Users\Sample\Trips")));
    setup.settle();
    let file = setup.file().expect("a file");
    assert!(file.contains(r"%USERPROFILE%\Trips"), "{file}");
    assert_eq!(setup.label("qa-message"), "Added “Trips” to Tools.");

    setup.click("qa-browse-folder");
    let done = setup.desktop.dialog.borrow_mut().take().expect("dialog");
    done(Some(PathBuf::from(r"C:\Users\Sample\Trips")));
    setup.settle();
    assert_eq!(setup.label("qa-error"), "Already added.");
}

#[test]
fn with_no_groups_adding_creates_apps() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some("version = 1\n"));
    setup.desktop.shell.0.lock().expect("fake").apps = apps();
    setup.show();
    setup.click("qa-invite-add");
    setup.type_text("aba");
    setup.click("qa-picker-row-0");
    let file = setup.file().expect("a file");
    assert!(file.contains("name = \"Pinned\""), "{file}");
    assert!(file.contains("Contoso.Abacus"));
}

#[test]
fn a_missing_app_is_located_in_the_picker() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(SMALL));
    {
        let mut disk = setup.desktop.shell.0.lock().expect("fake");
        disk.missing.insert(mail());
        disk.apps = apps();
    }
    setup.show();
    setup.click("qa-group-1");
    setup.click("qa-item-1-0");
    assert!(setup.find("qa-card-primary").is_some(), "Locate");
    setup.click("qa-card-primary");
    assert!(setup.find("qa-browse-file").is_some());
    setup.click("qa-picker-row-2");
    assert!(setup.find("qa-picker-search").is_none());
    assert_eq!(setup.label("qa-message"), "Located “Contoso Mail”.");
    let file = setup.file().expect("a file");
    assert!(file.contains("Contoso.Zebra") && file.contains("Contoso Mail"));
}

#[test]
fn closing_stops_the_app_worker() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(SMALL));
    setup.desktop.shell.0.lock().expect("fake").apps = apps();
    setup.show();
    setup.click("qa-group-0");
    assert_eq!(asked(&setup, "apps"), 0);
    let icons = asked(&setup, "icon");
    // open, and close before the worker ran
    setup
        .element("qa-folder-add")
        .invoke_accessible_default_action();
    let job = setup.desktop.jobs.borrow_mut().pop_back();
    setup.popup.close();
    job.expect("the app worker")();
    setup.settle();
    assert!(!setup.popup.is_open());
    assert_eq!(asked(&setup, "icon"), icons, "no app icon was read");
}
