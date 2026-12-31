//! The Converter window and what its scenarios share.

use e2e::{App, Desk, Window, open_tool_from_tray, wait_for, wait_until, windows_of};
use tt_win::input::Modifiers;

use crate::common::{SETTINGS, f_key};

/// The test hotkey of the Converter; the tool has no default one.
pub const OPEN: u16 = f_key(10);
pub const OPEN_NAME: &str = "Ctrl+Alt+Shift+F10";

pub const CTRL: Modifiers = Modifiers {
    ctrl: true,
    ..Modifiers::NONE
};
pub const KEY_A: u16 = 0x41;
pub const KEY_2: u16 = 0x32;

/// [`SETTINGS`] with a `[converter]` table holding `lines`.
pub fn settings(lines: &str) -> String {
    format!("{SETTINGS}\n[converter]\n{lines}")
}

pub fn converter(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|window| window.title() == "Converter")
}

/// The window, once it has the keyboard.
#[track_caller]
pub fn wait_open(app: &App) -> Window {
    wait_for("Converter with the keyboard", || {
        converter(app).filter(|window| window.target().is_foreground())
    })
}

#[track_caller]
pub fn wait_closed(app: &App) {
    wait_until("Converter to close", || converter(app).is_none());
}

/// Opens it by way of the tray; `None` after a skip.
#[track_caller]
pub fn open_from_tray(desk: &Desk, app: &App) -> Option<Window> {
    if !open_tool_from_tray(desk, app.pid(), "converter", "open-converter") {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return None;
    }
    Some(wait_open(app))
}

#[track_caller]
pub fn wait_focus(window: &Window, id: &str) {
    wait_until(&format!("the focus in {id}"), || {
        window.try_element(id).is_some_and(|e| e.has_focus())
    });
}

/// Replaces what a field holds by typing.
#[track_caller]
pub fn retype(desk: &Desk, window: &Window, id: &str, text: &str) {
    window.click(desk, id);
    wait_focus(window, id);
    window.press(desk, CTRL, KEY_A);
    window.type_text(desk, text);
}
