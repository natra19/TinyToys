//! Settings, keys and ids shared by the shell scenarios.

// each test binary uses a part of this module
#![allow(dead_code)]

use e2e::{App, Desk, Window, wait_until};
use tt_win::input::Modifiers;

pub const VK_TAB: u16 = 0x09;
pub const VK_ENTER: u16 = 0x0D;
pub const VK_ESCAPE: u16 = 0x1B;
pub const VK_F1: u16 = 0x70;

pub const fn f_key(number: u16) -> u16 {
    VK_F1 + number - 1
}

/// The modifiers of every test hotkey. Injected Win keys are swallowed on the test machine,
/// so no test hotkey uses Win.
pub const CHORD: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    shift: true,
    win: false,
};

/// Every default hotkey replaced; F1 to F9 in use, the Screen Capture scenarios take F10 to F12.
pub const SETTINGS: &str = r#"
[advanced_copy]
popup_hotkey = "Ctrl+Alt+Shift+F1"
plain_text_hotkey = "Ctrl+Alt+Shift+F2"
append_copy_hotkey = "Ctrl+Alt+Shift+F3"
copy_no_line_breaks_hotkey = "Ctrl+Alt+Shift+F4"

[always_on_top]
toggle_hotkey = "Ctrl+Alt+Shift+F5"

[color_picker]
pick_hotkey = "Ctrl+Alt+Shift+F6"

[desk_notes]
new_note_hotkey = "Ctrl+Alt+Shift+F7"
clipboard_note_hotkey = "Ctrl+Alt+Shift+F8"
toggle_all_hotkey = "Ctrl+Alt+Shift+F9"

[performance]
open_hotkey = ""

[performance.overlay]
toggle_hotkey = ""
"#;

/// Appended to [`SETTINGS`] so that the shell takes none of the user's usual hotkeys.
pub const NO_SHELL_HOTKEYS: &str = r#"
[quick_access]
open_hotkey = ""

[window_switcher]
open_hotkey = ""
"#;

/// Starts the app, opens its settings window and brings it to the front.
pub fn open(scenario: &'static str, desk: &Desk) -> (App, Window) {
    let app = App::launch(scenario, &format!("{SETTINGS}{NO_SHELL_HOTKEYS}"));
    let window = app.open_settings();
    window.activate(desk);
    (app, window)
}

/// Clicks a sidebar entry and waits for something only its page has.
pub fn go_to(desk: &Desk, window: &Window, nav: &str, marker: &str) {
    window.click(desk, nav);
    window.element(marker);
}

/// The saved value of `table.key` as text.
pub fn saved(app: &App, table: &str, key: &str) -> Option<String> {
    let value = app.settings().get(table)?.get(key)?.clone();
    Some(match value {
        toml::Value::String(text) => text,
        other => other.to_string(),
    })
}

#[track_caller]
pub fn wait_saved(app: &App, table: &str, key: &str, expected: &str) {
    let start = std::time::Instant::now();
    while saved(app, table, key).as_deref() != Some(expected) {
        assert!(
            start.elapsed() < e2e::TIMEOUT,
            "{table}.{key} is {:?}, not {expected}",
            saved(app, table, key)
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[track_caller]
pub fn wait_value(window: &Window, id: &str, expected: &str) {
    wait_until(&format!("{id} to read {expected}"), || {
        window.try_element(id).and_then(|e| e.value()).as_deref() == Some(expected)
    });
}

#[track_caller]
pub fn wait_name(window: &Window, id: &str, part: &str) {
    wait_until(&format!("{id} to say {part}"), || {
        window
            .try_element(id)
            .is_some_and(|e| e.name().contains(part))
    });
}

/// Presses Tab until the element has the focus.
#[track_caller]
pub fn tab_to(desk: &Desk, window: &Window, id: &str) {
    for _ in 0..60 {
        if window.try_element(id).is_some_and(|e| e.has_focus()) {
            return;
        }
        let before = focused(window);
        window.press(desk, Modifiers::NONE, VK_TAB);
        // the next Tab must not overtake this one
        let start = std::time::Instant::now();
        while focused(window) == before && start.elapsed().as_millis() < 500 {
            std::thread::yield_now();
        }
    }
    panic!("Tab never reached {id}");
}

fn focused(window: &Window) -> String {
    window.focused_id()
}
