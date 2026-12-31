//! CF-10 (large input), CF-11 (keyboard only) and CF-12 (hotkey, settings page and off), from
//! the spec's scenarios. None of them copies.

use e2e::{App, Desk, Window, hold_hotkey, wait_until};
use tt_win::input::Modifiers;

use crate::color_picker_support::keep_clipboard;
use crate::common::{
    CHORD, VK_ENTER, VK_ESCAPE, VK_TAB, go_to, open, tab_to, wait_name, wait_saved, wait_value,
};
use crate::compare_format::JSON;
use crate::compare_format_compare::lines;
use crate::compare_format_support::*;
use crate::converter_support::{CTRL, wait_focus};

/// About 8 MB of JSON; only its last line carries `TT-CF-END`.
fn large() -> String {
    let mut text = String::from("[\n");
    let mut id = 0_u32;
    while text.len() < 8 * 1024 * 1024 {
        text += &format!("{{\"id\":{id},\"t\":\"TT-CF\"}},\n");
        id += 1;
    }
    text + "{\"t\":\"TT-CF-END\"}]"
}

#[test]
#[ignore = "uses the real desktop"]
fn cf10_large_input() {
    let Some(desk) = Desk::acquire("CF-10") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let files = folder();
    let path = file(&files, "large.json", large().as_bytes());
    let app = App::launch("CF-10", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    open_file(&desk, &app, &window, "cf-open", &path);
    // `Working…` may be too short to be seen: only the outcome counts
    wait_name(&window, "cf-status", "Valid JSON");
    wait_row(&window, "Large input. Shown read-only; Clear to type.");
    assert!(
        window.try_element("cf-input").is_none(),
        "it can be typed in"
    );

    assert!(!window.shows("TT-CF-END"), "the end is already in view");
    window.click(&desk, "cf-input-viewer");
    window.press(&desk, CTRL, VK_END);
    wait_row(&window, "TT-CF-END");

    // closing right after asking for work drops it and the content
    window.click(&desk, "cf-mode-minify");
    window.press(&desk, CTRL, KEY_W);
    wait_closed(&app);
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    wait_value(&window, "cf-input", "");
    wait_row(&window, "The result appears here.");
}

/// Presses Tab until the focused element reports `name`, for groups that are one Tab stop.
#[track_caller]
fn tab_to_group(desk: &Desk, window: &Window, name: &str) {
    for _ in 0..60 {
        let before = window.focused_id();
        if before == name {
            return;
        }
        window.press(desk, Modifiers::NONE, VK_TAB);
        wait_until("the focus to move", || window.focused_id() != before);
    }
    panic!("Tab never reached {name}");
}

#[test]
#[ignore = "uses the real desktop"]
fn cf11_keyboard_only() {
    let Some(desk) = Desk::acquire("CF-11") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let files = folder();
    let left = file(&files, "left.txt", lines(&[]).as_bytes());
    let app = App::launch("CF-11", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    // format, as CF-01
    tab_to(&desk, &window, "cf-input");
    window.type_text(&desk, JSON);
    wait_name(&window, "cf-status", "Valid JSON · 5 lines");
    wait_row(&window, "Line 2:   \"b\": 1.50,");
    tab_to_group(&desk, &window, "Beautify or minify");
    window.press(&desk, Modifiers::NONE, VK_RIGHT);
    wait_row(&window, &format!("Line 1: {JSON}"));

    // compare, as CF-05: the left side from a file, the right one typed
    window.press(&desk, CTRL, VK_TAB);
    window.element("cf-left");
    window.press(&desk, CTRL, KEY_O);
    answer_dialog(&desk, &app, &left);
    wait_dialogs_closed(&app);
    wait_until("the left side to be read", || {
        let value = window.try_element("cf-left").and_then(|e| e.value());
        value.is_some_and(|value| value.contains("TT-CF line 30 old"))
    });
    tab_to(&desk, &window, "cf-right");
    window.type_text(&desk, "TT-CF line 01 old");
    window.press(&desk, CTRL, VK_ENTER);
    wait_name(&window, "cf-status", "1 change · +0 −29");
    wait_row(&window, "Change 1 of 1");
    window.press(&desk, Modifiers::NONE, VK_F8);
    wait_row(&window, "Change 1 of 1");
    tab_to_group(&desk, &window, "Side by side or unified");
    window.press(&desk, Modifiers::NONE, VK_RIGHT);
    wait_until("Unified to be chosen", || {
        window.element("cf-diff-unified").selected() == Some(true)
    });
    tab_to(&desk, &window, "cf-swap");
    window.press(&desk, Modifiers::NONE, VK_ENTER);
    wait_name(&window, "cf-status", "1 change · +29 −0");
    // Esc goes back to the inputs and never closes the window
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    window.element("cf-left");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    window.press(&desk, CTRL, KEY_W);
    wait_closed(&app);
}

#[test]
#[ignore = "uses the real desktop"]
fn cf12_hotkey_settings_and_off() {
    let Some(desk) = Desk::acquire("CF-12") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let is_free = || hold_hotkey(CHORD, OPEN).is_some();
    if !is_free() {
        desk.skip("another program owns Ctrl+Alt+Shift+F11");
        return;
    }
    let (app, page) = open("CF-12", &desk);
    let keys = "shortcut-open-compare-format-keys";
    go_to(&desk, &page, "nav-compare-format", keys);
    wait_value(&page, keys, "Not set");
    assert!(app.settings().get("compare_format").is_none_or(|table| {
        let key = table.get("open_hotkey").and_then(|key| key.as_str());
        key.unwrap_or_default().is_empty()
    }));

    page.click(&desk, keys);
    wait_value(&page, keys, "Recording");
    wait_focus(&page, keys);
    page.press(&desk, CHORD, OPEN);
    wait_saved(&app, "compare_format", "open_hotkey", OPEN_NAME);
    wait_until("the hotkey to be registered", || !is_free());

    page.press(&desk, CHORD, OPEN);
    let window = wait_open(&app);
    window.click(&desk, "cf-input");
    window.type_text(&desk, r#"{"a":1}"#);
    wait_row(&window, "Line 2:   \"a\": 1");
    // a second press focuses the window and keeps what is in it
    page.activate(&desk);
    page.press(&desk, CHORD, OPEN);
    let window = wait_open(&app);
    wait_value(&window, "cf-input", r#"{"a":1}"#);

    // a choice on the page reaches the open window
    page.activate(&desk);
    choose(&desk, &page, "default-indent", "4 spaces");
    wait_saved(&app, "compare_format", "indent", "4");
    window.activate(&desk);
    wait_value(&window, "cf-indent", "4 spaces");
    wait_row(&window, "Line 2:     \"a\": 1");
    // and the other way round
    choose(&desk, &window, "cf-indent", "Tab");
    wait_saved(&app, "compare_format", "indent", "tab");
    wait_value(&page, "default-indent", "Tab");
    page.activate(&desk);
    choose(&desk, &page, "default-diff-view", "Unified");
    window.activate(&desk);
    window.click(&desk, "cf-tab-compare");
    wait_until("Unified in the window", || {
        window.element("cf-diff-unified").selected() == Some(true)
    });
    window.click(&desk, "cf-diff-side");
    wait_value(&page, "default-diff-view", "Side by side");

    page.activate(&desk);
    page.click(&desk, "switch-compare-format");
    wait_saved(&app, "compare_format", "enabled", "false");
    wait_closed(&app);
    wait_until("the hotkey to be released", is_free);
    wait_until("the Open button to be disabled", || {
        !page.element("open-compare-format").is_enabled()
    });
}
