//! CV-05 (focus), CV-06 (typed input stays off the disk) and CV-07 (no default hotkey), from
//! the spec's scenarios. None of them copies.

use e2e::{App, Desk, TIMEOUT, hold_hotkey, tray_menu, wait_until};
use tt_win::input::{Modifiers, held_modifiers, wait_modifiers_released};
use tt_win::test_support::{ClipboardGuard, EditKind, TestWindow, WindowOptions, chord};

use crate::advanced_copy::front;
use crate::color_picker_support::keep_clipboard;
use crate::common::{CHORD, VK_ESCAPE, go_to, open, wait_saved, wait_value};
use crate::converter_support::*;
use crate::desk_notes_clipboard::files_holding;

/// A hotkey that is set, and the clipboard kept although nothing here should touch it.
fn prepare(desk: &Desk) -> Option<(ClipboardGuard, String)> {
    let clipboard = keep_clipboard(desk)?;
    if hold_hotkey(CHORD, OPEN).is_none() {
        desk.skip("another program owns Ctrl+Alt+Shift+F10");
        return None;
    }
    Some((
        clipboard,
        settings(&format!("open_hotkey = \"{OPEN_NAME}\"\n")),
    ))
}

#[test]
#[ignore = "uses the real desktop"]
fn cv05_escape_gives_the_focus_back() {
    let Some(desk) = Desk::acquire("CV-05") else {
        return;
    };
    let Some((_clipboard, settings)) = prepare(&desk) else {
        return;
    };
    let open_test_window =
        || TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let (first, second) = (open_test_window(), open_test_window());
    let app = App::launch("CV-05", &settings);
    let hotkey_from = |other: &TestWindow| {
        front(other);
        let target = other.target().expect("target");
        chord(&desk.session, &target, CHORD, OPEN).expect("hotkey");
        let window = wait_open(&app);
        wait_focus(&window, "unit-query");
        window
    };
    hotkey_from(&first);
    // Brought forward from the second window, the Converter has that one right under it, which
    // Windows would activate by itself. Focus must go to where it was before the opening.
    let window = hotkey_from(&second);

    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_closed(&app);
    let target = first.target().expect("target");
    wait_until("the focus back in the first test window", || {
        target.is_foreground()
    });
    wait_modifiers_released(TIMEOUT).expect("modifiers");
    let held = held_modifiers();
    assert_eq!(held, Modifiers::NONE, "a modifier stayed down");
}

#[test]
#[ignore = "uses the real desktop"]
fn cv06_typed_input_is_not_kept() {
    let Some(desk) = Desk::acquire("CV-06") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let marker = "TT-PRIVATE-9c1e";
    let mut app = App::launch("CV-06", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    wait_focus(&window, "unit-query");
    window.type_text(&desk, marker);
    wait_value(&window, "unit-query", marker);
    window.press(&desk, CTRL, KEY_2);
    wait_focus(&window, "time-input");
    window.type_text(&desk, marker);
    wait_value(&window, "time-input", marker);

    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_closed(&app);
    // the window's choices are saved as it closes, so there is something to search
    wait_saved(&app, "converter", "last_tab", "time");
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    assert_eq!(files_holding(app.data_dir(), marker), 0, "settings or logs");
}

#[test]
#[ignore = "uses the real desktop"]
fn cv07_no_hotkey_until_one_is_set() {
    let Some(desk) = Desk::acquire("CV-07") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let is_free = || hold_hotkey(CHORD, OPEN).is_some();
    if !is_free() {
        desk.skip("another program owns Ctrl+Alt+Shift+F10");
        return;
    }
    let (app, page) = open("CV-07", &desk);
    let keys = "shortcut-open-converter-keys";
    go_to(&desk, &page, "nav-converter", keys);
    wait_value(&page, keys, "Not set");
    assert!(app.settings().get("converter").is_none_or(|table| {
        table
            .get("open_hotkey")
            .and_then(|key| key.as_str())
            .unwrap_or_default()
            == ""
    }));

    page.click(&desk, keys);
    wait_value(&page, keys, "Recording");
    wait_focus(&page, keys);
    page.press(&desk, CHORD, OPEN);
    wait_saved(&app, "converter", "open_hotkey", OPEN_NAME);
    wait_until("the hotkey to be registered", || !is_free());

    page.press(&desk, CHORD, OPEN);
    let window = wait_open(&app);
    window.press(&desk, CHORD, OPEN);
    wait_closed(&app);

    page.activate(&desk);
    page.click(&desk, "switch-converter");
    wait_saved(&app, "converter", "enabled", "false");
    wait_until("the hotkey to be released", is_free);
    wait_until("Open Converter to be disabled", || {
        !page.element("open-converter").is_enabled()
    });
}
