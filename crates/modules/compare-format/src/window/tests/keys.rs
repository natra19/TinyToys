//! The keyboard: tabs, commands, Esc, ids.

use slint::ComponentHandle;
use slint::platform::Key;
use tt_core::settings::CompareTab;

use crate::module::tests::Setup;
use crate::window::TimerKind;

#[test]
fn every_format_control_has_its_id_and_a_label() {
    let setup = Setup::opened();
    setup.enter("{\"a\":1,\"a\":2}");
    let text = [
        "cf-tab-format",
        "cf-tab-compare",
        "cf-format",
        "cf-mode-beautify",
        "cf-mode-minify",
        "cf-indent",
        "cf-view-text",
        "cf-view-tree",
        "cf-input",
        "cf-paste",
        "cf-open",
        "cf-clear",
        "cf-result",
        "cf-copy-result",
        "cf-save-as",
        "cf-status",
    ];
    for id in text {
        let element = setup.element(id);
        let label = element.accessible_label();
        assert!(label.is_some_and(|l| !l.is_empty()), "{id}");
    }
    setup.click("cf-view-tree");
    for id in [
        "cf-tree",
        "cf-tree-search",
        "cf-expand-all",
        "cf-collapse-all",
        "cf-copy-path",
        "cf-copy-value",
    ] {
        assert!(setup.element(id).accessible_label().is_some(), "{id}");
    }
}

#[test]
fn ctrl_tab_switches_tabs_keeps_the_input_and_remembers() {
    let setup = Setup::opened();
    setup.enter("[1]");
    setup.key(&[Key::Control], Key::Tab);
    assert_eq!(setup.ui().get_tab(), 1);
    assert_eq!(
        setup.host.settings.borrow().compare_format.tab,
        CompareTab::Compare
    );
    assert!(setup.find("cf-input").is_none());
    setup.key(&[Key::Control], Key::Tab);
    assert_eq!(setup.ui().get_tab(), 0);
    assert_eq!(setup.input(), "[1]");
    assert_eq!(
        setup.element("cf-input").accessible_value().as_deref(),
        Some("[1]")
    );
}

#[test]
fn keys_open_copy_go_to_error_and_close() {
    let setup = Setup::opened();
    setup.key(&[Key::Control], "o");
    assert_eq!(setup.desktop.opens.borrow().len(), 1);
    // one dialog at a time
    setup.key(&[Key::Control], "o");
    assert_eq!(setup.desktop.opens.borrow().len(), 1);
    setup.enter("[1]");
    setup.key(&[Key::Control, Key::Shift], Key::Return);
    assert_eq!(setup.desktop.copies.borrow().len(), 1);
    setup.enter("[1,]");
    setup.ui().invoke_hold_keyboard();
    setup.key(&[], Key::F4);
    assert_eq!(setup.data(|d| d.get_input_caret()), 2);
    setup.key(&[Key::Control], "w");
    assert!(!setup.is_open());
}

#[test]
fn escape_cancels_work_first_and_never_closes() {
    let setup = Setup::opened();
    setup.type_only("[1]");
    setup.desktop.fire(TimerKind::Validate);
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    setup
        .ui()
        .window()
        .dispatch_event(slint::platform::WindowEvent::KeyPressed {
            text: Key::Escape.into(),
        });
    assert_eq!(setup.status(), "Cancelled.");
    setup.settle();
    for _ in 0..3 {
        setup.key(&[], Key::Escape);
    }
    assert!(setup.is_open());
    assert_eq!(setup.input(), "[1]");
}

#[test]
fn there_is_no_default_hotkey() {
    assert_eq!(
        tt_core::Settings::default().compare_format.open_hotkey,
        None
    );
}
