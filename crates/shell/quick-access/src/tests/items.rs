//! What the workers find: missing targets, icons and running apps.

use std::path::PathBuf;

use slint::Model;
use slint::platform::Key;
use tt_win::shell_items::IconImage;

use super::fake::Setup;
use super::fixtures::{LOOSE, budget, mail, window};
use crate::desktop::Signal;

fn with_missing_budget() -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let mut disk = setup.desktop.shell.0.lock().expect("fake");
    disk.missing.insert(budget());
    drop(disk);
    setup.show();
    setup.click("qa-item-0-3");
    setup
}

#[test]
fn a_missing_file_is_badged_and_its_card_offers_remove_and_locate() {
    let setup = with_missing_budget();
    assert_eq!(setup.label("qa-card"), "Can't find “Ngân sách.xlsx”");
    for id in ["qa-card-cancel", "qa-card-remove", "qa-card-primary"] {
        assert!(setup.find(id).is_some(), "{id}");
    }
    setup.click("qa-card-cancel");
    let name = setup.label("qa-item-0-3");
    assert_eq!(name, "Ngân sách.xlsx, Pinned, target missing");
    assert!(setup.launched().is_empty());
}

#[test]
fn remove_writes_the_file_and_undo_brings_the_item_back() {
    let setup = with_missing_budget();
    setup.click("qa-card-remove");
    assert_eq!(setup.label("qa-message"), "Removed Ngân sách.xlsx");
    assert!(!setup.file().expect("a file").contains("budget"));
    assert!(!setup.file().expect("a file").contains("Ngân sách"));
    assert_eq!(setup.shown().len(), 4);
    setup.click("qa-undo");
    assert!(setup.file().expect("a file").contains("Ngân sách"));
    assert_eq!(setup.shown().len(), 5);
    assert!(setup.find("qa-message").is_none());
}

#[test]
fn locate_keeps_the_popup_while_the_dialog_is_up_and_stores_the_new_path() {
    let setup = with_missing_budget();
    setup.click("qa-card-primary");
    assert_eq!(setup.lines(), ["dialog folder=false"]);
    setup.signal(Signal::FocusLost);
    assert!(setup.popup.is_open());
    let done = setup.desktop.dialog.borrow_mut().take().expect("a dialog");
    done(Some(PathBuf::from(r"C:\Users\Sample\Archive\New.xlsx")));
    setup.settle();
    assert_eq!(setup.label("qa-message"), "Located “New.xlsx”.");
    let file = setup.file().expect("written");
    assert!(file.contains(r"%USERPROFILE%\Archive\New.xlsx"), "{file}");
}

#[test]
fn closing_closes_a_dialog_that_is_up() {
    let setup = with_missing_budget();
    setup.click("qa-card-primary");
    setup.popup.close();
    assert!(setup.lines().contains(&"dialog closed".to_owned()));
}

#[test]
fn a_shell_icon_replaces_the_placeholder_and_is_asked_for_once() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let picture = IconImage {
        width: 36,
        height: 36,
        rgba: vec![200; 36 * 36 * 4],
    };
    let mut disk = setup.desktop.shell.0.lock().expect("fake");
    disk.icons.insert(mail(), picture);
    drop(disk);
    setup.show();
    let shell_icons =
        |setup: &Setup| setup.qa(|qa| qa.get_tiles().iter().filter(|i| !i.colorize).count());
    assert_eq!(shell_icons(&setup), 1);
    setup.popup.close();
    setup.settle();
    setup.desktop.shell.0.lock().expect("fake").asked.clear();
    setup.show();
    assert_eq!(shell_icons(&setup), 1, "from the cache");
    let asked = setup.desktop.shell.0.lock().expect("fake").asked.clone();
    // the file and the folder have no picture to keep, in either of their two sizes
    assert_eq!(asked.iter().filter(|a| *a == "icon").count(), 4);
}

fn running(windows: usize) -> Setup {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let mut disk = setup.desktop.shell.0.lock().expect("fake");
    disk.windows = (1..=windows as isize)
        .map(|id| window(id, "Contoso.Mail", &format!("Inbox {id}"), id == 2))
        .collect();
    drop(disk);
    setup.show();
    setup
}

#[test]
fn a_running_app_is_marked_and_named_and_the_hint_says_what_enter_does() {
    let setup = running(1);
    assert_eq!(setup.label("qa-item-0-2"), "Contoso Mail, Pinned, running");
    setup.type_text("mail");
    assert_eq!(
        setup.label("qa-hint"),
        "Enter switches, Ctrl+Enter opens a new one"
    );
    setup.key(Key::Return);
    assert_eq!(setup.lines(), ["switch 1"]);
    assert!(!setup.popup.is_open());
}

#[test]
fn ctrl_enter_starts_a_new_one() {
    let setup = running(1);
    setup.type_text("mail");
    setup.ctrl(Key::Return);
    assert_eq!(setup.launched(), [mail()]);
}

#[test]
fn several_windows_are_listed_and_one_is_chosen_with_the_keyboard() {
    let setup = running(2);
    setup.click("qa-item-0-2");
    assert_eq!(setup.label("qa-card"), "Contoso Mail: 2 windows");
    assert_eq!(setup.label("qa-card-window-0"), "Inbox 1");
    assert_eq!(setup.label("qa-card-window-1"), "Inbox 2, Minimized");
    setup.key(Key::DownArrow);
    setup.key(Key::Return);
    assert_eq!(setup.lines(), ["switch 2"]);
    assert!(!setup.popup.is_open());
}

#[test]
fn the_card_can_start_a_new_window() {
    let setup = running(2);
    setup.click("qa-item-0-2");
    setup.click("qa-card-primary");
    assert_eq!(setup.launched(), [mail()]);
}

#[test]
fn a_switch_that_fails_keeps_the_popup_with_the_message() {
    let setup = running(1);
    setup.desktop.switches.set(false);
    setup.click("qa-item-0-2");
    assert_eq!(setup.label("qa-error"), "Can't switch to “Contoso Mail”.");
    assert!(setup.popup.is_open());
}

#[test]
fn a_program_that_is_not_certain_gets_no_mark() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let mut disk = setup.desktop.shell.0.lock().expect("fake");
    let mut other = window(1, "Contoso.Other", "Elsewhere", false);
    other.facts.exe_path = Some(r"C:\Invented\mail.exe".into());
    disk.windows = vec![other];
    disk.exes.insert(mail(), r"C:\Invented\mail.exe".into());
    drop(disk);
    setup.show();
    assert_eq!(setup.label("qa-item-0-2"), "Contoso Mail, Pinned");
}
