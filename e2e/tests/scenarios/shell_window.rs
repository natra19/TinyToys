//! SH-01 to SH-03, SH-11: start, the settings window, navigation and keyboard basics.

use crate::common::*;
use e2e::{App, Desk, wait_until};
use tt_win::input::Modifiers;

/// Sidebar id and something only that page has.
const PAGES: [(&str, &str); 9] = [
    ("nav-advanced-copy", "shortcut-paste-popup-keys"),
    ("nav-always-on-top", "shortcut-pin-toggle-keys"),
    ("nav-color-picker", "shortcut-pick-color-keys"),
    ("nav-awake", "shortcut-awake-toggle-keys"),
    ("nav-desk-notes", "shortcut-new-note-keys"),
    ("nav-shortcuts", "shortcut-search"),
    ("nav-general", "reset-settings"),
    ("nav-about", "version"),
    ("nav-overview", "open-advanced-copy"),
];

#[test]
#[ignore = "uses the real desktop"]
fn sh01_start_shows_only_the_tray_icon() {
    let Some(_desk) = Desk::acquire("SH-01") else {
        return;
    };
    let app = App::launch("SH-01", SETTINGS);
    assert!(app.has_tray_icon());
    assert!(app.settings_window().is_none(), "a window opened at start");
}

#[test]
#[ignore = "uses the real desktop"]
fn sh02_second_start_opens_the_settings_window() {
    let Some(desk) = Desk::acquire("SH-02") else {
        return;
    };
    let app = App::launch("SH-02", SETTINGS);
    // checks that the second process exits with code 0
    let window = app.open_settings();
    window.element("nav-overview");
    assert!(!app.has_ended());

    window.activate(&desk);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::NONE
    };
    window.press(&desk, alt, f_key(4));
    wait_until("the window to close", || app.settings_window().is_none());
    assert!(app.has_tray_icon() && !app.has_ended());
    app.open_settings().element("nav-overview");
}

#[test]
#[ignore = "uses the real desktop"]
fn sh03_every_page_by_mouse_and_keyboard() {
    let Some(desk) = Desk::acquire("SH-03") else {
        return;
    };
    let (_app, window) = open("SH-03", &desk);
    for (nav, marker) in PAGES {
        go_to(&desk, &window, nav, marker);
        assert_eq!(window.element(nav).selected(), Some(true), "{nav}");
    }
    for (nav, marker) in PAGES {
        tab_to(&desk, &window, nav);
        window.press(&desk, Modifiers::NONE, VK_ENTER);
        window.element(marker);
        assert_eq!(window.element(nav).selected(), Some(true), "{nav}");
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn sh11_tab_space_and_escape() {
    let Some(desk) = Desk::acquire("SH-11") else {
        return;
    };
    let (app, window) = open("SH-11", &desk);
    tab_to(&desk, &window, "nav-advanced-copy");
    window.press(&desk, Modifiers::NONE, u16::from(b' '));
    window.element("shortcut-paste-popup-keys");

    let keys = "shortcut-paste-popup-keys";
    tab_to(&desk, &window, keys);
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_value(&window, keys, "Recording");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_value(&window, keys, "Set");
    // the focus stays where it was and nothing changed
    assert!(window.element(keys).has_focus(), "focus left the editor");
    let hotkey = saved(&app, "advanced_copy", "popup_hotkey");
    assert_eq!(hotkey.as_deref(), Some("Ctrl+Alt+Shift+F1"));

    // Escape elsewhere closes nothing
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    window.element(keys);
    assert!(app.settings_window().is_some());
}
