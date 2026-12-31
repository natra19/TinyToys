//! Ending processes: only the confirm button of the dialog for the current request confirms.

use slint::platform::Key;

use crate::engine::{Blocked, EndRequest, EndScope, Event};
use crate::window::fake::*;

/// The window with the builder's row selected.
fn start() -> Rig {
    let rig = Rig::testing();
    rig.fill();
    rig.click("proc-row-7344");
    rig
}

fn prepared(rig: &Rig) -> Vec<(EndRequest, EndScope)> {
    rig.calls()
        .into_iter()
        .filter_map(|c| match c {
            Call::Prepare(id, scope) => Some((id, scope)),
            _ => None,
        })
        .collect()
}

fn answer(rig: &Rig, request: EndRequest) {
    let targets = vec![(identity(7344), "Sample Builder".to_owned())];
    rig.event(Event::EndReady(request, targets));
}

fn confirmed(rig: &Rig) -> bool {
    rig.calls().iter().any(|c| matches!(c, Call::Confirm(_)))
}

fn cancelled(rig: &Rig, request: EndRequest) -> bool {
    rig.calls().contains(&Call::Cancel(request))
}

fn ask(rig: &Rig) -> EndRequest {
    rig.key(Key::Delete);
    prepared(rig).last().expect("prepared").0
}

#[test]
fn the_dialog_appears_only_for_the_current_request() {
    let rig = start();
    let id = ask(&rig);
    assert!(rig.find("dlg-title").is_none());
    answer(&rig, id - 1);
    assert!(rig.find("dlg-title").is_none());
    answer(&rig, id);
    assert_eq!(rig.label("dlg-title"), "End Sample Builder?");
    assert!(rig.label("dlg-body").contains("PID 7344"));
    assert!(
        rig.label("dlg-body")
            .contains("Unsaved work in this app will be lost.")
    );
}

#[test]
fn cancel_has_the_focus_so_enter_and_escape_end_nothing() {
    for key in [Key::Return, Key::Escape] {
        let rig = start();
        let id = ask(&rig);
        answer(&rig, id);
        rig.key(key);
        assert!(rig.find("dlg-title").is_none());
        assert!(cancelled(&rig, id));
        assert!(!confirmed(&rig));
    }
}

#[test]
fn only_the_confirm_button_confirms() {
    let rig = start();
    let id = ask(&rig);
    answer(&rig, id);
    rig.key(Key::Tab);
    rig.key(Key::Return);
    assert!(rig.calls().contains(&Call::Confirm(id)));
    assert!(!cancelled(&rig, id));
    rig.event(Event::Ended {
        request: id,
        ended: 0,
        not_ended: 1,
    });
    assert!(
        rig.window
            .ui()
            .get_toast()
            .contains("Couldn't end Sample Builder.")
    );
}

#[test]
fn held_keys_neither_confirm_nor_ask_twice() {
    let rig = start();
    let id = ask(&rig);
    rig.repeat(Key::Delete);
    assert_eq!(prepared(&rig).len(), 1);
    answer(&rig, id);
    rig.key(Key::Tab);
    rig.repeat(Key::Return);
    rig.repeat(Key::Delete);
    assert!(!confirmed(&rig));
    assert!(rig.find("dlg-title").is_some());
}

#[test]
fn a_newer_request_cancels_the_older_one() {
    let rig = start();
    let first = ask(&rig);
    let second = ask(&rig);
    assert!(cancelled(&rig, first));
    answer(&rig, first);
    assert!(rig.find("dlg-title").is_none());
    answer(&rig, second);
    assert!(rig.find("dlg-title").is_some());
}

#[test]
fn leaving_the_tab_escape_and_closing_drop_the_request() {
    let rig = start();
    let id = ask(&rig);
    rig.press(&[Key::Control], "2");
    assert!(cancelled(&rig, id));
    rig.press(&[Key::Control], "1");
    rig.click("proc-row-7344");
    let id = ask(&rig);
    rig.key(Key::Escape);
    assert!(cancelled(&rig, id));
    let id = ask(&rig);
    answer(&rig, id);
    let engine = rig.engine.clone();
    drop(rig);
    assert!(engine.0.borrow().contains(&Call::Cancel(id)));
}

#[test]
fn a_tree_and_a_group_name_their_scope() {
    let rig = start();
    rig.press(&[Key::Shift], Key::Delete);
    let (id, scope) = prepared(&rig).pop().expect("prepared");
    assert_eq!(scope, EndScope::Tree(identity(7344)));
    let targets = [7344, 9100].map(|p| (identity(p), format!("p{p}")));
    rig.event(Event::EndReady(id, targets.to_vec()));
    assert!(rig.label("dlg-title").contains("process tree"));
    assert_eq!(rig.label("dlg-confirm"), "End tree");
    rig.key(Key::Escape);
    rig.key(Key::Home);
    rig.key(Key::Delete);
    let (id, scope) = prepared(&rig).pop().expect("prepared");
    let EndScope::Tasks(tasks) = scope else {
        panic!("tasks");
    };
    assert_eq!(tasks.len(), 3);
    let targets = tasks.iter().map(|t| (*t, "Sample Browser".to_owned()));
    rig.event(Event::EndReady(id, targets.collect()));
    assert_eq!(rig.label("dlg-confirm"), "End all");
    assert!(rig.label("dlg-body").contains("3 processes"));
}

#[test]
fn blocked_requests_explain_themselves() {
    let rig = start();
    let id = ask(&rig);
    rig.event(Event::EndBlocked(id, Blocked::Gone));
    assert!(rig.find("dlg-title").is_none());
    assert!(rig.window.ui().get_toast().contains("already ended"));
    let id = ask(&rig);
    rig.event(Event::EndBlocked(
        id,
        Blocked::Refused(crate::rules::Refusal::NoAccess),
    ));
    assert!(rig.find("dlg-taskmgr").is_some());
    rig.click("dlg-taskmgr");
    assert!(rig.calls().contains(&Call::TaskManager));
    assert!(!confirmed(&rig));
}

#[test]
fn refused_rows_open_the_dialog_without_asking_the_engine() {
    for (pid, offers) in [(1188, true), (4, false)] {
        let rig = Rig::testing();
        rig.fill();
        rig.click(&format!("proc-row-{pid}"));
        rig.key(Key::Delete);
        assert!(prepared(&rig).is_empty());
        assert!(rig.label("dlg-title").starts_with("Can't end"));
        assert_eq!(rig.find("dlg-taskmgr").is_some(), offers);
        assert!(rig.find("dlg-confirm").is_none());
        assert_eq!(rig.label("dlg-cancel"), "Close");
        rig.key(Key::Return);
        assert!(rig.find("dlg-title").is_none());
        assert!(!rig.calls().contains(&Call::TaskManager));
    }
}
