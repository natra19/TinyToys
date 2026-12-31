//! The states, messages, keys and stale work of the tab.

use std::io::Write as _;

use slint::ComponentHandle;
use slint::platform::{Key, WindowEvent};
use tt_core::settings::{DiffView, Whitespace};

use super::*;
use crate::window::{Reply, TimerKind};

#[test]
fn an_empty_tab_asks_for_text_and_one_side_is_enough() {
    let setup = opened();
    assert_eq!(status(&setup), "Add text on both sides to compare.");
    assert!(!data(&setup, |d| d.get_compare_enabled()));
    assert!(!data(&setup, |d| d.get_swap_enabled()));
    setup.key(&[Key::Control], Key::Return);
    assert_eq!(stage(&setup), 0);
    type_side(&setup, "cf-left", "a");
    assert_eq!(status(&setup), "Ctrl+Enter compares.");
    setup.click("cf-compare");
    assert_eq!(stage(&setup), 1);
    assert_eq!(status(&setup), "1 change · +0 −1");
}

#[test]
fn every_control_has_its_id_and_a_label() {
    let setup = opened();
    // the menu's items are there while it is open
    setup.click("cf-options");
    for id in [
        "menu-as-json",
        "menu-ignore-case",
        "menu-ignore-eol",
        "menu-collapse",
        "menu-whitespace-keep",
        "menu-whitespace-trailing",
        "menu-whitespace-all",
    ] {
        let label = setup.element(id).accessible_label();
        assert!(label.is_some_and(|l| !l.is_empty()), "{id}");
    }
    setup.key(&[], Key::Escape);
    let inputs = [
        "cf-stage-inputs",
        "cf-stage-result",
        "cf-compare",
        "cf-swap",
        "cf-diff-side",
        "cf-diff-unified",
        "cf-options",
        "cf-left",
        "cf-right",
        "cf-left-paste",
        "cf-left-open",
        "cf-left-clear",
        "cf-right-paste",
        "cf-right-open",
        "cf-right-clear",
        "cf-status",
    ];
    let labelled = |id: &str| {
        let label = setup.element(id).accessible_label();
        assert!(label.is_some_and(|l| !l.is_empty()), "{id}");
    };
    inputs.iter().for_each(|id| labelled(id));
    type_side(&setup, "cf-left", "a");
    setup.click("cf-compare");
    labelled("cf-diff");
    // the way through the changes is there once there are changes
    labelled("cf-prev-change");
    labelled("cf-next-change");
    labelled("cf-swap");
}

#[test]
fn result_and_inputs_switch_and_escape_goes_back() {
    let setup = compared("a", "b");
    assert_eq!(stage(&setup), 1);
    assert!(setup.find("cf-left").is_none());
    setup.key(&[], Key::Escape);
    assert_eq!(stage(&setup), 0);
    assert_eq!(
        setup.element("cf-left").accessible_value().as_deref(),
        Some("a")
    );
    // the result is still of these inputs
    setup.click("cf-stage-result");
    assert_eq!(stage(&setup), 1);
    assert!(setup.desktop.jobs.borrow().is_empty());
    setup.click("cf-stage-inputs");
    setup.key(&[], Key::Escape);
    assert!(setup.is_open());
}

#[test]
fn typing_drops_the_result_and_result_compares_again() {
    let setup = compared("a", "b");
    setup.click("cf-stage-inputs");
    type_side(&setup, "cf-right", "a");
    assert_eq!(status(&setup), "Ctrl+Enter compares.");
    setup.click("cf-stage-result");
    assert_eq!(status(&setup), "The two sides are identical.");
}

#[test]
fn keys_paste_and_open_go_to_the_side_that_had_the_keyboard() {
    let setup = opened();
    setup.key(&[Key::Control], "v");
    setup.clipboard(Clip::Text("first".into()));
    act(&setup, |d| {
        // as a click into the right box does
        let mut pane = d.get_right();
        pane.focus_serial += 1;
        d.set_right(pane);
    });
    setup.key(&[Key::Shift], Key::Insert);
    setup.clipboard(Clip::Text("second".into()));
    assert_eq!(data(&setup, |d| d.get_left_text()), "first");
    assert_eq!(data(&setup, |d| d.get_right_text()), "second");
    setup.key(&[Key::Control], "o");
    assert_eq!(setup.desktop.opens.borrow().len(), 1);
}

#[test]
fn private_clipboard_text_changes_nothing() {
    let setup = compared("a", "b");
    setup.click("cf-stage-inputs");
    setup.click("cf-right-paste");
    setup.clipboard(Clip::Private);
    assert_eq!(data(&setup, |d| d.get_right_text()), "b");
    assert_eq!(setup.notices(), ["Private content isn't shown here."]);
}

#[test]
fn swap_exchanges_text_names_and_compares_again() {
    let setup = opened();
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("old.json");
    let mut file = std::fs::File::create(&path).expect("file");
    file.write_all(b"[1]\n").expect("write");
    drop(file);
    setup.click("cf-left-open");
    let token = setup.desktop.opens.borrow()[0].0;
    setup.reply(Reply::Chosen {
        token,
        path: Some(path),
    });
    setup.settle();
    type_side(&setup, "cf-right", "[1]\n[2]\n");
    setup.click("cf-compare");
    assert_eq!(status(&setup), "1 change · +1 −0");
    setup.click("cf-swap");
    assert_eq!(status(&setup), "1 change · +0 −1");
    assert_eq!(data(&setup, |d| d.get_left().title), "Left");
    assert_eq!(data(&setup, |d| d.get_right().title), "old.json");
    assert_eq!(data(&setup, |d| d.get_right_text()), "[1]\n");
}

#[test]
fn options_compare_again_and_are_remembered() {
    let setup = compared("A  b\r\nc", "a b\nc");
    assert_eq!(status(&setup), "1 change · +1 −1");
    act(&setup, |d| d.invoke_ignore_case_requested(true));
    assert_eq!(status(&setup), "1 change · +1 −1");
    act(&setup, |d| d.invoke_whitespace_requested(2));
    assert_eq!(status(&setup), "No differences with the current options.");
    act(&setup, |d| d.invoke_ignore_eol_requested(false));
    assert_eq!(status(&setup), "1 change · +1 −1");
    act(&setup, |d| d.invoke_view_requested(1));
    act(&setup, |d| d.invoke_collapse_requested(false));
    let stored = setup.host.settings.borrow().compare_format.clone();
    assert!(stored.ignore_case && !stored.ignore_line_endings && !stored.collapse_unchanged);
    assert_eq!(stored.whitespace, Whitespace::All);
    assert_eq!(stored.diff_view, DiffView::Unified);
}

#[test]
fn stored_choices_are_used_and_settings_changes_apply() {
    let mut setup = opened_with(|s| s.compare_format.diff_view = DiffView::Unified);
    assert_eq!(data(&setup, |d| d.get_view()), 1);
    let mut settings = setup.host.settings.borrow().clone();
    settings.compare_format.diff_view = DiffView::SideBySide;
    tt_core::Module::settings_changed(&mut setup.module, &settings);
    setup.settle();
    assert_eq!(data(&setup, |d| d.get_view()), 0);
}

#[test]
fn an_option_changed_while_comparing_wins() {
    let setup = compared("A", "a");
    act_without_jobs(&setup, |d| d.invoke_ignore_case_requested(true));
    // the old result stays, dimmed, and cannot be stepped through
    assert!(data(&setup, |d| d.get_diff_view().dimmed));
    assert!(!data(&setup, |d| d.get_can_step()));
    data(&setup, |d| d.invoke_ignore_case_requested(false));
    setup.settle();
    assert_eq!(status(&setup), "1 change · +1 −1");
    assert!(!data(&setup, |d| d.get_diff_view().dimmed));
}

fn act_without_jobs(setup: &Setup, work: impl FnOnce(&CompareData<'_>)) {
    data(setup, work);
    setup.turn();
}

#[test]
fn text_typed_while_comparing_drops_the_job() {
    let setup = opened();
    type_side(&setup, "cf-left", "a");
    act_without_jobs(&setup, |d| d.invoke_compare());
    setup.element("cf-left").set_accessible_value("ab");
    setup.turn();
    setup.settle();
    assert_eq!(stage(&setup), 0);
    assert_eq!(status(&setup), "Ctrl+Enter compares.");
}

#[test]
fn working_is_shown_and_escape_cancels_it() {
    let setup = opened();
    type_side(&setup, "cf-left", "a");
    act_without_jobs(&setup, |d| d.invoke_compare());
    assert_eq!(
        setup
            .desktop
            .armed(TimerKind::Working)
            .map(|d| d.as_millis()),
        Some(150)
    );
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    assert_eq!(status(&setup), "Working…");
    assert!(setup.find("cf-cancel").is_some());
    setup.ui().window().dispatch_event(WindowEvent::KeyPressed {
        text: Key::Escape.into(),
    });
    assert_eq!(status(&setup), "Cancelled.");
    setup.settle();
    assert_eq!(stage(&setup), 0);
    assert!(setup.find("cf-cancel").is_none());
}

#[test]
fn cancel_on_the_other_tab_leaves_the_comparison_running() {
    let setup = compared("a", "b");
    act_without_jobs(&setup, |d| d.invoke_ignore_case_requested(true));
    setup.ui().invoke_tab_requested(0);
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup.data(|d| d.invoke_cancel());
    setup.settle();
    setup.ui().invoke_tab_requested(1);
    setup.settle();
    assert_eq!(status(&setup), "1 change · +1 −1");
    assert_eq!(stage(&setup), 1);
}

#[test]
fn closing_while_comparing_runs_nothing() {
    let setup = opened();
    type_side(&setup, "cf-left", "a");
    act_without_jobs(&setup, |d| d.invoke_compare());
    setup.key(&[Key::Control], "w");
    assert!(!setup.is_open());
    assert!(setup.desktop.jobs.borrow().is_empty());
    assert_eq!(setup.host.failures.get(), 0);
}

#[test]
fn the_tab_keeps_its_result_across_a_tab_change() {
    let setup = compared("a", "b");
    setup.ui().invoke_tab_requested(0);
    setup.settle();
    setup.ui().invoke_tab_requested(1);
    setup.settle();
    assert_eq!(stage(&setup), 1);
    assert!(rows(&setup).iter().any(|r| r.starts_with("Changed.")));
}

/// AC-11: the UI thread only queues the work, and Cancel does not wait for it.
#[test]
fn large_input_is_compared_and_indexed_off_the_ui_thread() {
    let setup = opened();
    let text = numbered(120_000, &[]);
    assert!(text.len() > 1 << 20);
    paste(&setup, "cf-left-paste", &text);
    assert!(data(&setup, |d| d.get_left().large));
    paste(
        &setup,
        "cf-right-paste",
        &numbered(120_000, &[(60_000, "other")]),
    );
    act_without_jobs(&setup, |d| d.invoke_compare());
    assert_eq!(setup.desktop.jobs.borrow().len(), 1);
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    data(&setup, |d| d.invoke_cancel());
    assert_eq!(status(&setup), "Cancelled.");
    setup.settle();
    setup.click("cf-compare");
    assert_eq!(status(&setup), "1 change · +1 −1");
    // collapsed it is small; with every line its rows are indexed by a job
    act_without_jobs(&setup, |d| d.invoke_collapse_requested(false));
    assert!(!setup.desktop.jobs.borrow().is_empty());
    setup.settle();
    assert!(rows(&setup).iter().any(|r| r.starts_with("Changed.")));
}
