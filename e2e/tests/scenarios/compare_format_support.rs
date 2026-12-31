//! The Compare & Format window, its file dialogs and what its scenarios share. Everything a
//! scenario puts in is a synthetic `TT-CF` marker or a file it made in a temporary folder.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use e2e::{
    App, Desk, TIMEOUT, Window, dialogs_of, open_tool_from_tray, wait_for, wait_until,
    window_report, windows_of,
};
use tempfile::TempDir;
use tt_win::input::Modifiers;
use tt_win::test_support::pump_until;

use crate::common::{SETTINGS, VK_ENTER, f_key};

const TITLE: &str = "Compare & Format";
/// The test hotkey of the tool; it has no default one.
pub const OPEN: u16 = f_key(11);
pub const OPEN_NAME: &str = "Ctrl+Alt+Shift+F11";

pub const SHIFT: Modifiers = Modifiers {
    shift: true,
    ..Modifiers::NONE
};
pub const VK_END: u16 = 0x23;
pub const VK_HOME: u16 = 0x24;
pub const VK_RIGHT: u16 = 0x27;
pub const VK_DOWN: u16 = 0x28;
pub const VK_DELETE: u16 = 0x2E;
pub const VK_F4: u16 = 0x73;
pub const VK_F8: u16 = 0x77;
pub const KEY_C: u16 = 0x43;
pub const KEY_O: u16 = 0x4F;
pub const KEY_W: u16 = 0x57;

/// [`SETTINGS`] with a `[compare_format]` table holding `lines`.
pub fn settings(lines: &str) -> String {
    format!("{SETTINGS}\n[compare_format]\n{lines}")
}

pub fn compare_window(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|window| window.title() == TITLE)
}

/// The window, once it has the keyboard.
#[track_caller]
pub fn wait_open(app: &App) -> Window {
    wait_for("Compare & Format with the keyboard", || {
        compare_window(app).filter(|window| window.target().is_foreground())
    })
}

#[track_caller]
pub fn wait_closed(app: &App) {
    let start = Instant::now();
    while let Some(window) = compare_window(app) {
        // the focus is named only while it is in this window, never in another program's
        assert!(
            start.elapsed() < TIMEOUT,
            "timed out waiting for Compare & Format to close; the focus is on {:?}",
            window.target().is_foreground().then(|| window.focused_id())
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Opens it by way of the tray; `None` after a skip.
#[track_caller]
pub fn open_from_tray(desk: &Desk, app: &App) -> Option<Window> {
    if !open_tool_from_tray(desk, app.pid(), "compare-format", "open-compare-format") {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return None;
    }
    Some(wait_open(app))
}

/// Waits for a row (or any element) whose name holds `part`.
#[track_caller]
pub fn wait_row(window: &Window, part: &str) {
    wait_until(&format!("a row saying {part}"), || window.shows(part));
}

/// A file in the scenario's own folder.
#[track_caller]
pub fn file(folder: &TempDir, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.path().join(name);
    fs::write(&path, bytes).expect("test file");
    path
}

pub fn folder() -> TempDir {
    tempfile::Builder::new()
        .prefix("tt-cf-")
        .tempdir()
        .expect("temporary folder")
}

/// The app's own dialog that holds the element `id`.
#[track_caller]
pub fn wait_dialog(app: &App, id: &str) -> Window {
    wait_for(&format!("the app's dialog with {id}"), || {
        dialogs_of(app.pid())
            .into_iter()
            .find(|dialog| dialog.try_element(id).is_some())
    })
}

/// Puts `path` into the file name box of the app's open or save dialog and presses Enter.
/// The path is set, not typed: the dialog is Windows' own and not under test, and it loses
/// injected characters. Returns the dialog.
#[track_caller]
pub fn answer_dialog(desk: &Desk, app: &App, path: &Path) -> Window {
    let dialog = wait_for("the app's file dialog", || {
        dialogs_of(app.pid())
            .into_iter()
            .find(|dialog| dialog.target().is_foreground())
    });
    // the file name box of the open dialog is 1148, of the save dialog 1001
    wait_until("the focus in the file name box", || {
        matches!(dialog.focused_id().as_str(), "1148" | "1001")
    });
    let text = path.to_str().expect("a path as text");
    dialog.set_focused_value(text);
    wait_file_name(&dialog, text);
    dialog.press(desk, Modifiers::NONE, VK_ENTER);
    dialog
}

/// Waits until the file name box holds exactly what was set.
#[track_caller]
fn wait_file_name(dialog: &Window, text: &str) {
    let start = Instant::now();
    loop {
        let value = dialog.focused_value();
        if value.as_deref() == Some(text) {
            return;
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "the file name box holds {:?}, set was {:?}",
            value.map(|value| without_temp(&value)),
            without_temp(text)
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// The temporary folder is under the user's profile, whose name stays out of messages.
fn without_temp(text: &str) -> String {
    let temp = std::env::temp_dir();
    text.replace(temp.to_string_lossy().trim_end_matches('\\'), "<temp>")
}

/// What is left of the app's dialogs: the file name box of a file dialog, the text of a
/// question. Folder listings are never read.
fn dialog_report(app: &App) -> Vec<String> {
    let mut report: Vec<String> = dialogs_of(app.pid())
        .iter()
        .map(|dialog| {
            let read = |id| {
                let element = dialog.try_element(id)?;
                Some(without_temp(
                    &element.value().unwrap_or_else(|| element.name()),
                ))
            };
            format!(
                "{:?}: foreground {}, file name {:?}, question {:?}",
                dialog.title(),
                dialog.target().is_foreground(),
                read("1148").or_else(|| read("1001")),
                ["MainInstruction", "ContentText", "65535"].map(read)
            )
        })
        .collect();
    let windows = window_report(app.pid()).into_iter();
    report.extend(windows.filter(|window| window.ends_with("visible=true")));
    report
}

#[track_caller]
pub fn wait_dialogs_closed(app: &App) {
    let start = Instant::now();
    while !dialogs_of(app.pid()).is_empty() {
        assert!(
            start.elapsed() < TIMEOUT,
            "timed out waiting for the dialogs to close: {:#?}",
            dialog_report(app)
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// Clicks `button` until a file dialog comes up: the app ignores the click while it is still
/// busy with the answer of the dialog before, which nothing on screen tells.
#[track_caller]
pub fn ask_for_dialog(desk: &Desk, app: &App, window: &Window, button: &str) {
    let asked = (0..5).any(|_| {
        window.click(desk, button);
        pump_until(Duration::from_secs(2), || !dialogs_of(app.pid()).is_empty())
    });
    assert!(asked, "{button} opens no file dialog");
}

/// Clicks an Open file button and picks `path`.
#[track_caller]
pub fn open_file(desk: &Desk, app: &App, window: &Window, button: &str, path: &Path) {
    ask_for_dialog(desk, app, window, button);
    answer_dialog(desk, app, path);
    wait_dialogs_closed(app);
}

/// Opens a list and clicks one of its choices.
#[track_caller]
pub fn choose(desk: &Desk, window: &Window, list: &str, choice: &str) {
    window.click(desk, list);
    let item = window.item(choice);
    window.click_element(desk, &item, choice);
}
