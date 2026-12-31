//! Where the keyboard is when things come and go.

use slint::platform::{Key, WindowEvent};
use slint::{ComponentHandle, SharedString};

use crate::module::tests::Setup;
use crate::ui::{CompareData, FormatData, ViewerEvent, ViewerEventKind};
use crate::window::{Clip, Reply, TimerKind};

/// A key press that runs no job, unlike [`Setup::key`].
fn press(setup: &Setup, modifiers: &[Key], key: impl Into<SharedString>) {
    let ui = setup.ui();
    let window = ui.window();
    let key: SharedString = key.into();
    let down = |text: SharedString| window.dispatch_event(WindowEvent::KeyPressed { text });
    let up = |text: SharedString| window.dispatch_event(WindowEvent::KeyReleased { text });
    modifiers.iter().for_each(|&m| down(m.into()));
    down(key.clone());
    up(key);
    modifiers.iter().rev().for_each(|&m| up(m.into()));
    setup.turn();
}

fn compare<T>(setup: &Setup, read: impl FnOnce(&CompareData<'_>) -> T) -> T {
    read(&setup.ui().global::<CompareData<'_>>())
}

fn tab_until(setup: &Setup, there: impl Fn(&Setup) -> bool) {
    for _ in 0..60 {
        press(setup, &[], Key::Tab);
        if there(setup) {
            return;
        }
    }
    panic!("Tab never got there");
}

fn on_format_status(button: i32) -> impl Fn(&Setup) -> bool {
    move |s| s.data(|d| d.get_status_focus()) == button
}

fn on_compare_status(button: i32) -> impl Fn(&Setup) -> bool {
    move |s| compare(s, |d| d.get_status_focus()) == button
}

fn compare_tab() -> Setup {
    let setup = Setup::opened();
    setup.ui().invoke_tab_requested(1);
    setup.settle();
    setup
}

fn sides(setup: &Setup, left: &str, right: &str) {
    setup.element("cf-left").set_accessible_value(left);
    setup.element("cf-right").set_accessible_value(right);
    setup.settle();
}

fn compared() -> Setup {
    let setup = compare_tab();
    sides(&setup, "a", "b");
    setup.key(&[Key::Control], Key::Return);
    assert_eq!(compare(&setup, |d| d.get_stage()), 1);
    setup
}

/// `Working…` is up and the job has not run.
fn formatting() -> Setup {
    let setup = Setup::opened();
    setup.type_only("[1]");
    setup.desktop.fire(TimerKind::Validate);
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup
}

fn comparing() -> Setup {
    let setup = compare_tab();
    sides(&setup, "a", "b");
    setup.ui().global::<CompareData<'_>>().invoke_compare();
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup
}

fn paste_by_shortcut(setup: &Setup, text: &str) {
    setup.key(&[Key::Control, Key::Shift], "v");
    setup.clipboard(Clip::Text(text.to_owned()));
}

fn go_to_line_open() -> Setup {
    let setup = Setup::opened();
    setup.enter("[1]");
    let event = ViewerEvent {
        kind: ViewerEventKind::Key,
        text: "g".into(),
        ctrl: true,
        ..Default::default()
    };
    setup
        .ui()
        .global::<FormatData<'_>>()
        .invoke_result_event(event);
    setup.turn();
    assert!(setup.find("cf-go-to-line").is_some());
    setup
}

#[test]
fn what_removes_the_focused_element_leaves_a_key_receiver() {
    type Case = (&'static str, fn() -> Setup);
    let cases: [Case; 10] = [
        ("Inputs clicked from the result", || {
            let setup = compared();
            setup.click("cf-stage-inputs");
            setup
        }),
        ("Result clicked from a side", || {
            let setup = compared();
            setup.click("cf-stage-inputs");
            setup.click("cf-stage-result");
            setup
        }),
        ("Format's Cancel pressed", || {
            let setup = formatting();
            tab_until(&setup, on_format_status(2));
            press(&setup, &[], Key::Return);
            setup
        }),
        ("Format's job done under Cancel", || {
            let setup = formatting();
            tab_until(&setup, on_format_status(2));
            setup.settle();
            setup
        }),
        ("Compare's Cancel pressed", || {
            let setup = comparing();
            tab_until(&setup, on_compare_status(2));
            press(&setup, &[], Key::Return);
            setup
        }),
        ("Compare's job done under Cancel", || {
            let setup = comparing();
            tab_until(&setup, on_compare_status(2));
            setup.settle();
            setup
        }),
        ("Go to error gone by a paste", || {
            let setup = Setup::opened();
            setup.enter("[1,]");
            tab_until(&setup, on_format_status(1));
            paste_by_shortcut(&setup, "[2]");
            setup
        }),
        ("the duplicate keys gone by a paste", || {
            let setup = Setup::opened();
            setup.enter("{\"a\":1,\"a\":2}");
            tab_until(&setup, on_format_status(3));
            setup.select(0, 13);
            tab_until(&setup, on_format_status(3));
            paste_by_shortcut(&setup, "[2]");
            setup
        }),
        ("Compare's Go to error gone by a swap", || {
            let setup = compare_tab();
            sides(&setup, "[1", "[1]");
            setup
                .ui()
                .global::<CompareData<'_>>()
                .invoke_as_json_requested(true);
            setup.key(&[Key::Control], Key::Return);
            tab_until(&setup, on_compare_status(1));
            setup.ui().global::<CompareData<'_>>().invoke_swap();
            setup.settle();
            setup
        }),
        ("Go to line closed by new content", || {
            let setup = go_to_line_open();
            setup
                .ui()
                .global::<FormatData<'_>>()
                .invoke_indent_requested(1);
            setup.settle();
            setup
        }),
    ];
    for (name, case) in cases {
        let setup = case();
        setup.turn();
        press(&setup, &[Key::Control], "w");
        assert!(!setup.is_open(), "no key receiver: {name}");
    }
}

#[test]
fn arrows_stay_on_both_strips() {
    let setup = Setup::opened();
    tab_until(&setup, |s| s.ui().get_tabs_focused());
    setup.key(&[], Key::RightArrow);
    assert_eq!(setup.ui().get_tab(), 1);
    setup.key(&[], Key::LeftArrow);
    assert_eq!(
        setup.ui().get_tab(),
        0,
        "the second arrow did not reach the strip"
    );

    let setup = compared();
    setup.click("cf-stage-inputs");
    tab_until(&setup, |s| compare(s, |d| d.get_stage_tabs_focused()));
    setup.key(&[], Key::RightArrow);
    assert_eq!(compare(&setup, |d| d.get_stage()), 1);
    setup.key(&[], Key::LeftArrow);
    assert_eq!(compare(&setup, |d| d.get_stage()), 0);
}

#[test]
fn paste_keys_act_only_in_an_input() {
    let nothing_read = |setup: &Setup, place: &str| {
        press(setup, &[Key::Control], "v");
        press(setup, &[Key::Shift], Key::Insert);
        assert!(setup.desktop.reads.borrow().is_empty(), "{place}");
    };
    let setup = go_to_line_open();
    nothing_read(&setup, "go to line");

    let setup = Setup::opened();
    setup.enter("[1]");
    setup.click("cf-view-tree");
    setup.key(&[Key::Control], "f");
    nothing_read(&setup, "tree search");

    let setup = compared();
    nothing_read(&setup, "a Compare result");
    press(&setup, &[Key::Control, Key::Shift], "v");
    assert!(setup.desktop.reads.borrow().is_empty());

    let setup = Setup::opened();
    press(&setup, &[Key::Shift], Key::Insert);
    assert_eq!(
        setup.desktop.reads.borrow().len(),
        1,
        "the input has the keyboard"
    );
}

#[test]
fn input_panes_and_the_window_are_not_tab_stops() {
    let setup = Setup::opened();
    setup.enter("[1]");
    // Clear, Open file, Paste, then the view tabs
    for _ in 0..4 {
        press(&setup, &[Key::Shift], Key::Backtab);
    }
    setup.key(&[], Key::RightArrow);
    assert_eq!(setup.data(|d| d.get_view()), 1, "a stop in the input pane");

    // back from the first stop is the last one
    let setup = Setup::opened();
    setup.enter("[1]");
    tab_until(&setup, |s| s.ui().get_tabs_focused());
    // Save as, in the footer
    press(&setup, &[Key::Shift], Key::Backtab);
    press(&setup, &[], Key::Return);
    assert_eq!(
        setup.desktop.saves.borrow().len(),
        1,
        "a stop at the window"
    );
}

#[test]
fn typing_wins_over_a_file_being_read() {
    let folder = tempfile::tempdir().expect("folder");
    let path = folder.path().join("a.json");
    std::fs::write(&path, "[\"file\"]").expect("file");
    let setup = Setup::opened();
    setup.click("cf-open");
    let (token, _) = setup.desktop.opens.borrow_mut().remove(0);
    setup.reply(Reply::Chosen {
        token,
        path: Some(path),
    });
    setup.type_only("typed");
    setup.settle();
    assert_eq!(setup.input(), "typed");
}

#[test]
fn a_tree_chosen_while_formatting_appears() {
    let setup = formatting();
    setup
        .ui()
        .global::<FormatData<'_>>()
        .invoke_view_requested(1);
    setup.turn();
    setup.key(&[Key::Control], Key::Tab);
    setup.key(&[Key::Control], Key::Tab);
    assert_eq!(setup.data(|d| d.get_result()), 2);
}

#[test]
fn cancel_of_a_tree_build_shows_the_text_as_chosen() {
    let setup = Setup::opened();
    setup.enter("[1]");
    setup
        .ui()
        .global::<FormatData<'_>>()
        .invoke_view_requested(1);
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup.ui().global::<FormatData<'_>>().invoke_cancel();
    setup.settle();
    assert_eq!(
        (setup.data(|d| d.get_view()), setup.data(|d| d.get_result())),
        (0, 1)
    );
    setup.click("cf-view-tree");
    assert_eq!(setup.data(|d| d.get_result()), 2);
}

#[test]
fn working_and_cancel_belong_to_the_tab_with_the_job() {
    let setup = formatting();
    setup.ui().invoke_tab_requested(1);
    setup.turn();
    assert!(setup.find("cf-cancel").is_none());
    assert_ne!(compare(&setup, |d| d.get_status()), "Working…");
}

#[test]
fn formats_cancel_leaves_a_comparison_running() {
    let setup = comparing();
    setup.ui().invoke_tab_requested(0);
    setup.turn();
    setup.type_only("[1]");
    setup.desktop.fire(TimerKind::Validate);
    setup.turn();
    setup.ui().global::<FormatData<'_>>().invoke_cancel();
    setup.settle();
    setup.ui().invoke_tab_requested(1);
    setup.settle();
    assert_eq!(compare(&setup, |d| d.get_status()), "1 change · +1 −1");
}

#[test]
fn a_size_the_screen_forced_is_not_remembered() {
    let setup = Setup::opened_with(|s| {
        s.compare_format.window_width = 1600;
        s.compare_format.window_height = 900;
    });
    setup.desktop.placed.set(Some((1000, 680)));
    setup
        .ui()
        .window()
        .set_size(slint::PhysicalSize::new(1000, 600));
    press(&setup, &[Key::Control], "w");
    let stored = setup.host.settings.borrow().compare_format.clone();
    // the width is as placed, the height was changed by hand
    assert_eq!((stored.window_width, stored.window_height), (1600, 600));
}

#[test]
fn clear_empties_the_tree_search() {
    let setup = Setup::opened();
    setup.enter("[1]");
    setup.click("cf-view-tree");
    setup
        .ui()
        .global::<FormatData<'_>>()
        .invoke_search_edited("1".into());
    setup.settle();
    setup.click("cf-clear");
    assert_eq!(setup.data(|d| d.get_search()), "");
}
