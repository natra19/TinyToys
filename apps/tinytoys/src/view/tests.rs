//! The settings window, headless, driven by accessible id.

use i_slint_backend_testing::{ElementHandle, ElementQuery};
use slint::ComponentHandle;

use super::*;
use crate::controller::tests::{Setup, setup_with};
use crate::registry::tests::Fault;
use crate::ui::AppState;

fn open(setup: &mut Setup) -> (MainWindow, View) {
    i_slint_backend_testing::init_no_event_loop();
    let window = MainWindow::new().expect("window");
    let view = View::new(&window, &mut setup.controller);
    window.show().expect("show");
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 720.0));
    (window, view)
}

fn find(window: &MainWindow, id: &str) -> Option<ElementHandle> {
    let wanted = id.to_owned();
    ElementQuery::from_root(window)
        .match_predicate(move |e| e.accessible_id().is_some_and(|i| i == wanted.as_str()))
        .find_first()
}

fn get(window: &MainWindow, id: &str) -> ElementHandle {
    find(window, id).unwrap_or_else(|| panic!("no element with accessible-id {id}"))
}

#[test]
fn the_sidebar_and_overview_list_all_ten_tools() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    for slug in [
        "advanced-copy",
        "always-on-top",
        "color-picker",
        "awake",
        "desk-notes",
        "converter",
        "compare-format",
        "performance",
        "screen-capture",
        "http-client",
    ] {
        get(&window, &format!("nav-{slug}"));
        get(&window, &format!("switch-{slug}"));
    }
    for id in [
        "nav-overview",
        "nav-quick-access",
        "nav-quick-switch",
        "nav-shortcuts",
        "nav-general",
        "nav-about",
        "switch-quick-access",
        "switch-quick-switch",
    ] {
        get(&window, id);
    }
    assert!(find(&window, "fix-shortcut").is_none());
}

#[test]
fn sidebar_shortcuts_and_off_state_follow_switches_and_registration() {
    let mut setup = setup_with(Fault::None, &["Alt+Shift+V", "Ctrl+Alt+V"]);
    let (window, view) = open(&mut setup);
    let state = window.global::<AppState>();
    let tools = state.get_tools();
    // Screen Capture registered default
    assert_eq!(tools.row_data(0).expect("capture").shortcut, "Win+Shift+Z");
    // Advanced Copy could not register default or fallback: empty
    assert_eq!(tools.row_data(2).expect("copy").shortcut, "");
    // Performance registered default
    assert_eq!(tools.row_data(6).expect("perf").shortcut, "Alt+Shift+M");
    // Awake has no default shortcut: empty
    assert_eq!(tools.row_data(5).expect("awake").shortcut, "");
    // Shell features show their registered shortcuts
    let shell = state.get_shell_features();
    assert_eq!(shell.row_data(0).expect("qa").shortcut, "Alt+Space");
    assert_eq!(shell.row_data(1).expect("qs").shortcut, "Alt+`");

    // Switching Performance off clears its sidebar shortcut and marks its accessible name Off
    setup.controller.set_enabled(ModuleId::Performance, false);
    view.refresh(&window, &mut setup.controller);
    assert_eq!(
        window
            .global::<AppState>()
            .get_tools()
            .row_data(6)
            .expect("perf")
            .shortcut,
        ""
    );
    assert_eq!(
        get(&window, "nav-performance")
            .accessible_label()
            .as_deref(),
        Some("Performance, Off")
    );

    // Switching Quick Switch off clears its sidebar shortcut and marks its accessible name Off
    setup
        .controller
        .set_shell_enabled(crate::shell::ShellAction::WindowSwitcher, false);
    view.refresh(&window, &mut setup.controller);
    assert_eq!(
        window
            .global::<AppState>()
            .get_shell_features()
            .row_data(1)
            .expect("qs")
            .shortcut,
        ""
    );
    assert_eq!(
        get(&window, "nav-quick-switch")
            .accessible_label()
            .as_deref(),
        Some("Quick Switch, Off")
    );
}

#[test]
fn a_switch_asks_rust_and_shows_the_answer() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    let asked = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = asked.clone();
    window
        .global::<AppState>()
        .on_toggle_tool(move |tool, on| seen.set(Some((tool, on))));
    get(&window, "switch-desk-notes").invoke_accessible_default_action();
    assert_eq!(asked.get(), Some((3, false)));

    setup.controller.set_enabled(ModuleId::DeskNotes, false);
    view.refresh(&window, &mut setup.controller);
    let switch = get(&window, "switch-desk-notes");
    assert_eq!(switch.accessible_checked(), Some(false));
}

#[test]
fn every_page_has_its_controls() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, _view) = open(&mut setup);
    let pages: [(i32, &[&str]); 12] = [
        (
            3,
            &[
                "switch-advanced-copy",
                "shortcut-paste-popup-keys",
                "more-shortcuts",
            ],
        ),
        (4, &["switch-desk-notes", "shortcut-new-note-keys"]),
        (
            9,
            &[
                "switch-converter",
                "open-converter",
                "shortcut-open-converter-keys",
                "work-start",
                "work-end",
            ],
        ),
        (
            8,
            &[
                "switch-compare-format",
                "open-compare-format",
                "shortcut-open-compare-format-keys",
                "default-indent",
                "default-diff-view",
            ],
        ),
        (
            7,
            &[
                "switch-performance",
                "open-performance",
                "shortcut-open-performance-keys",
                "set-perf-interval",
                "set-perf-group",
            ],
        ),
        (
            1,
            &[
                "switch-screen-capture",
                "capture-now",
                "shortcut-capture-screen-keys",
                "shortcut-record-screen-keys",
                "shortcut-capture-last-region-keys",
                "shortcut-open-capture-card-keys",
                "set-capture-show-card",
                "set-capture-auto-save",
                "set-capture-screenshots-folder",
                "set-capture-recordings-folder",
                "set-capture-frame-rate",
            ],
        ),
        (
            10,
            &[
                "switch-http-client",
                "open-http-client",
                "shortcut-open-http-client-keys",
                "set-http-collections-folder",
                "set-http-timeout",
                "set-http-follow-redirects",
                "set-http-proxy",
                "set-http-history",
                "set-http-history-entries",
                "set-http-history-bodies",
            ],
        ),
        (
            11,
            &[
                "quick-access-enabled",
                "shortcut-open-quick-access-keys",
                "quick-access-restore",
            ],
        ),
        (
            12,
            &[
                "switcher-enabled",
                "open-quick-switch-page",
                "shortcut-open-window-switcher-keys",
            ],
        ),
        (
            13,
            &[
                "shortcut-search",
                "needs-attention",
                "shortcut-open-tinytoys-keys",
                "shortcut-awake-toggle-keys",
            ],
        ),
        (
            14,
            &["theme-dark", "open-settings-folder", "reset-settings"],
        ),
        (15, &["source-link", "version"]),
    ];
    // tall enough that nothing is scrolled out of sight
    window
        .window()
        .set_size(slint::LogicalSize::new(960.0, 2000.0));
    for (page, ids) in pages {
        window.set_page(page);
        for id in ids {
            get(&window, id);
        }
    }
}

#[test]
fn a_recording_row_is_updated_in_place() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    window.set_page(3);
    let keys = get(&window, "shortcut-paste-plain-keys");
    let index = crate::catalog::index_of("paste-plain").expect("action");
    setup.controller.start_recording(index);
    view.refresh(&window, &mut setup.controller);
    assert!(keys.is_valid(), "the focused editor must survive an update");
    assert_eq!(keys.accessible_value().as_deref(), Some("Recording"));
}

#[test]
fn a_taken_shortcut_shows_a_message_with_fix() {
    let mut setup = setup_with(Fault::None, &["Alt+Shift+V"]);
    let (window, _view) = open(&mut setup);
    get(&window, "fix-shortcut").invoke_accessible_default_action();
    assert_eq!(window.get_page(), 3);
}

fn settle() {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(200));
}

fn press(window: &MainWindow, key: impl Into<SharedString>) {
    let text = key.into();
    let native = window.window();
    native.dispatch_event(slint::platform::WindowEvent::KeyPressed { text: text.clone() });
    native.dispatch_event(slint::platform::WindowEvent::KeyReleased { text });
    settle();
}

/// Keyboard only: Tab leaves the key button for Clear, Reset and Cancel; Esc cancels there.
#[test]
fn the_recording_buttons_work_by_keyboard() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    window.set_page(3);
    let state = window.global::<AppState>();
    let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let seen = log.clone();
    state.on_record(move |action| seen.borrow_mut().push(format!("record {action}")));
    let seen = log.clone();
    state.on_capture_keys(move |on| seen.borrow_mut().push(format!("capture {on}")));
    let seen = log.clone();
    state.on_cancel_recording(move || seen.borrow_mut().push("cancel".to_owned()));
    let seen = log.clone();
    state.on_clear(move |action| seen.borrow_mut().push(format!("clear {action}")));

    let keys = get(&window, "shortcut-paste-plain-keys");
    keys.invoke_accessible_default_action();
    let index = crate::catalog::index_of("paste-plain").expect("action");
    setup.controller.start_recording(index);
    view.refresh(&window, &mut setup.controller);
    settle();
    log.borrow_mut().clear();

    press(&window, slint::platform::Key::Tab);
    assert_eq!(*log.borrow(), ["capture false"]);
    press(&window, " ");
    assert_eq!(
        log.borrow().last().map(String::as_str),
        Some("clear paste-plain")
    );
    // on to Cancel
    press(&window, slint::platform::Key::Tab);
    press(&window, slint::platform::Key::Tab);
    log.borrow_mut().clear();
    press(&window, slint::platform::Key::Return);
    assert_eq!(*log.borrow(), ["cancel"]);
    log.borrow_mut().clear();
    press(&window, slint::platform::Key::Escape);
    assert_eq!(log.borrow().last().map(String::as_str), Some("cancel"));
}

/// A rejected key press must not look as if nothing arrived.
#[test]
fn a_key_that_is_no_shortcut_says_why_while_recording() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    window.set_page(3);
    let index = crate::catalog::index_of("paste-plain").expect("action");
    setup.controller.start_recording(index);
    setup
        .controller
        .key_input(tt_core::Modifiers::NONE, tt_core::Key::from_name("F5"));
    view.refresh(&window, &mut setup.controller);
    settle();

    let message = get(&window, "shortcut-paste-plain-message");
    let expected = tt_core::Hotkey::new(
        tt_core::Modifiers::NONE,
        tt_core::Key::from_name("F5").expect("key"),
    )
    .expect_err("F5 alone is no hotkey")
    .to_string();
    let shown = message
        .accessible_label()
        .unwrap_or_default()
        .to_lowercase();
    assert!(shown.contains(&expected.to_lowercase()), "{shown}");
}

#[test]
fn overview_open_shortcut_updates_live_and_leads_to_shortcuts_page() {
    let mut setup = setup_with(Fault::None, &[]);
    let (window, view) = open(&mut setup);
    let state = window.global::<AppState>();
    let caps = || -> Vec<String> {
        state
            .get_open_hotkey_keys()
            .iter()
            .map(|s| s.to_string())
            .collect()
    };
    assert_eq!(caps(), ["Alt", "Shift", "Space"]);
    assert_eq!(state.get_open_hotkey_note(), "");

    // Clearing updates Overview immediately to Not set.
    let open_idx = crate::catalog::index_of("open-tinytoys").expect("action");
    setup.controller.clear_hotkey(open_idx);
    view.refresh(&window, &mut setup.controller);
    assert!(caps().is_empty());
    assert_eq!(state.get_open_hotkey_note(), "Not set");

    // Reassigning updates Overview immediately.
    setup
        .controller
        .set_hotkey(open_idx, Some("Ctrl+Alt+K".parse().expect("hotkey")))
        .expect("free");
    view.refresh(&window, &mut setup.controller);
    assert_eq!(caps(), ["Ctrl", "Alt", "K"]);

    // Activating the Overview button navigates to the Shortcuts page with the row visible.
    get(&window, "open-tinytoys-shortcut").invoke_accessible_default_action();
    assert_eq!(window.get_page(), 13);
    get(&window, "shortcut-open-tinytoys-keys");
}
