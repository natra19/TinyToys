//! The file users panel.

use std::path::PathBuf;

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::platform::Key;
use tt_core::perf::{AppKind, FileUser};
use tt_win::restart_manager::FileUsersError;

use crate::engine::{EndScope, Event};
use crate::file_users::Holder;
use crate::window::fake::*;

fn holder(pid: u32, name: &str, kind: AppKind) -> Holder {
    Holder {
        user: FileUser {
            identity: identity(pid),
            name: name.to_owned(),
            kind,
        },
        image: "x.exe".to_owned(),
    }
}

/// The check of the newest `file_users` call, and its path.
fn asked(rig: &Rig) -> (u64, PathBuf) {
    let found = rig.calls().into_iter().rev().find_map(|c| match c {
        Call::FileUsers(check, path) => Some((check, path)),
        _ => None,
    });
    found.expect("asked")
}

fn choose(rig: &Rig, path: &str) -> u64 {
    rig.press(&[Key::Control], "o");
    assert!(rig.calls().iter().any(|c| matches!(c, Call::ChooseFile(_))));
    rig.event(Event::FileChosen(Ok(Some(path.into()))));
    asked(rig).0
}

fn answer(rig: &Rig, check: u64, result: Result<Vec<Holder>, FileUsersError>) {
    rig.event(Event::FileUsers(check, result));
}

fn by_label(rig: &Rig, label: &str) -> Option<ElementHandle> {
    let wanted = label.to_owned();
    ElementQuery::from_root(rig.window.ui())
        .match_predicate(move |e| e.accessible_label().is_some_and(|l| l == wanted.as_str()))
        .find_first()
}

fn press(rig: &Rig, label: &str) {
    by_label(rig, label)
        .unwrap_or_else(|| panic!("no {label}"))
        .invoke_accessible_default_action();
    rig.settle();
}

fn enabled(rig: &Rig, id: &str) -> bool {
    rig.element(id).accessible_enabled().unwrap_or(true)
}

fn open() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig
}

#[test]
fn choosing_a_file_lists_its_users_with_the_note() {
    let rig = open();
    let check = choose(&rig, r"D:\Work\report.docx");
    assert_eq!(rig.label("file-users-message"), "Checking...");
    assert!(!enabled(&rig, "file-users-again"));
    answer(
        &rig,
        check,
        Ok(vec![holder(10236, "Sample Writer", AppKind::App)]),
    );
    assert!(by_label(&rig, "PID 10236 · App").is_some());
    assert!(by_label(&rig, "Show Sample Writer").is_some());
    assert!(
        rig.label("file-users-note")
            .starts_with("The list may be incomplete.")
    );
    assert!(rig.find("proc-details").is_none());
}

#[test]
fn end_task_uses_the_rules_dialog_and_identity_of_the_list() {
    let rig = open();
    let check = choose(&rig, r"D:\a.txt");
    let users = vec![
        holder(10236, "Sample Writer", AppKind::App),
        holder(1188, "Guard", AppKind::Service("g".to_owned())),
        holder(812, "Client Server", AppKind::Critical),
    ];
    answer(&rig, check, Ok(users));
    // tall enough for all three, rows scrolled out of view are not found
    rig.resize(960, 1000);
    let can = |name: &str| {
        let button = by_label(&rig, &format!("End task {name}")).expect("button");
        (button.accessible_enabled(), button.accessible_description())
    };
    assert_eq!(can("Sample Writer").0, Some(true));
    let refused = can("Guard");
    assert_eq!(refused.0, Some(false), "no rights, as in the list");
    assert!(
        refused
            .1
            .expect("why")
            .starts_with("Windows doesn't let TinyToys")
    );
    assert_eq!(can("Client Server").0, Some(false));
    press(&rig, "End task Sample Writer");
    let request = rig.calls().into_iter().find_map(|c| match c {
        Call::Prepare(request, scope) => Some((request, scope)),
        _ => None,
    });
    let (request, scope) = request.expect("prepared");
    assert_eq!(scope, EndScope::Tasks(vec![identity(10236)]));
    rig.event(Event::EndReady(
        request,
        vec![(identity(10236), "Sample Writer".to_owned())],
    ));
    assert!(!rig.calls().contains(&Call::Confirm(request)), "asks first");
}

#[test]
fn show_selects_the_row_and_escape_returns_to_the_list() {
    let rig = open();
    let check = choose(&rig, r"D:\a.txt");
    answer(
        &rig,
        check,
        Ok(vec![holder(10236, "Sample Writer", AppKind::App)]),
    );
    press(&rig, "Show Sample Writer");
    let data = slint::ComponentHandle::global::<crate::ui::ProcData<'_>>(rig.window.ui());
    let at = usize::try_from(data.get_selected()).expect("selected");
    assert!(rig.rows()[at].starts_with("Sample Writer"));
    assert!(rig.find("file-users").is_some(), "the panel stays");
    rig.key(Key::Escape);
    assert!(rig.find("file-users").is_none());
}

#[test]
fn folder_missing_and_failure_have_their_texts_and_late_answers_are_ignored() {
    let rig = open();
    let check = choose(&rig, r"D:\folder");
    answer(&rig, check, Err(FileUsersError::Folder));
    assert_eq!(
        rig.label("file-users-message"),
        "Folders aren't supported. Choose a file."
    );
    assert!(!enabled(&rig, "file-users-again"));
    let second = choose(&rig, r"D:\b.txt");
    assert_ne!(second, check);
    answer(&rig, check, Ok(Vec::new()));
    assert_eq!(rig.label("file-users-message"), "Checking...");
    answer(&rig, second, Err(FileUsersError::Missing));
    assert_eq!(
        rig.label("file-users-message"),
        "That file no longer exists."
    );
    rig.click("file-users-again");
    let (third, path) = asked(&rig);
    assert!(third != second && path == *r"D:\b.txt");
    answer(&rig, third, Err(FileUsersError::Windows(29)));
    assert_eq!(
        rig.label("file-users-message"),
        "Couldn't check this file. (error 29)"
    );
    rig.click("file-users-close");
    assert!(rig.find("file-users").is_none());
    answer(&rig, third, Ok(Vec::new()));
    assert!(rig.find("file-users").is_none());
}

#[test]
fn f5_in_the_panel_checks_again_and_in_the_list_does_nothing() {
    let rig = open();
    let check = choose(&rig, r"D:\a.txt");
    answer(&rig, check, Ok(Vec::new()));
    assert_eq!(
        rig.label("file-users-message"),
        "No app using this file was found."
    );
    rig.clear();
    rig.key(Key::F5);
    assert!(matches!(rig.calls().first(), Some(Call::FileUsers(..))));
    assert!(!rig.calls().contains(&Call::SampleNow));
}

#[test]
fn a_dropped_file_is_checked_and_only_the_first_of_several() {
    let rig = open();
    rig.press(&[Key::Control], "2");
    rig.window.dropped(r"D:\first.txt".into());
    rig.window.dropped(r"D:\second.txt".into());
    rig.settle();
    assert_eq!(asked(&rig).1, PathBuf::from(r"D:\first.txt"));
    assert_eq!(rig.window.ui().get_tab(), 0);
    assert_eq!(
        rig.window.ui().get_toast(),
        "Only the first file is checked."
    );
    let asks = rig
        .calls()
        .iter()
        .filter(|c| matches!(c, Call::FileUsers(..)))
        .count();
    assert_eq!(asks, 1);
}
