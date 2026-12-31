//! What the HTTP scenarios share: a collection put into the data folder before the app starts,
//! the window, and sending.
//!
//! The tool is registered only while the app's switch for unfinished tools is on; these
//! scenarios need such a build. Every request goes to the test server on 127.0.0.1, no proxy.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use e2e::{App, Desk, Window, open_tool_from_tray, wait_for, windows_of};
use tt_win::input::Modifiers;

use crate::common::{NO_SHELL_HOTKEYS, SETTINGS, VK_ENTER, wait_name};

const TITLE: &str = "HTTP Client";

/// A file of the test collection: its path there and its text.
pub type File = (&'static str, String);

pub fn collection_file(name: &str) -> File {
    let text =
        format!("format = 1\nid = \"5f0c1b7a-2d3e-4a5b-8c9d-0e1f2a3b4c5d\"\nname = \"{name}\"\n");
    ("collection.toml", text)
}

/// A saved request; `rest` is more TOML.
pub fn request(path: &'static str, name: &str, url: &str, rest: &str) -> File {
    let text = format!("format = 1\nname = \"{name}\"\nurl = \"{url}\"\n{rest}");
    (path, text)
}

pub fn collection_folder(data: &Path) -> PathBuf {
    data.join("tt-collection")
}

/// Starts the app with the collection `files` open, `environment` chosen and `folders`
/// expanded. Without files nothing is open.
pub fn launch(
    scenario: &'static str,
    files: &[File],
    environment: Option<&str>,
    folders: &[&str],
) -> App {
    let settings =
        format!("{SETTINGS}{NO_SHELL_HOTKEYS}\n[http_client]\nenabled = true\nproxy = \"none\"\n");
    App::launch_prepared(scenario, &settings, |data| {
        if files.is_empty() {
            return;
        }
        let root = collection_folder(data);
        for (path, text) in files {
            let file = root.join(path);
            fs::create_dir_all(file.parent().expect("a folder")).expect("folder");
            fs::write(file, text).expect("collection file");
        }
        let expanded: Vec<String> = [""]
            .iter()
            .chain(folders)
            .map(|folder| format!("\"{folder}\""))
            .collect();
        let environment = environment
            .map(|name| format!("environment = \"{name}\"\n"))
            .unwrap_or_default();
        let state = format!(
            "version = 1\n[[open]]\npath = '{}'\n{environment}expanded = [{}]\n",
            root.display(),
            expanded.join(", ")
        );
        fs::create_dir_all(data.join("http")).expect("folder");
        fs::write(data.join("http").join("state.toml"), state).expect("state");
    })
}

/// Opens the window by way of the tray; `None` after a skip.
#[track_caller]
pub fn open_window(desk: &Desk, app: &App) -> Option<Window> {
    if !open_tool_from_tray(desk, app.pid(), "http-client", "open-http-client") {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return None;
    }
    let window = wait_for("HTTP Client with the keyboard", || {
        window_of(app).filter(|w| w.target().is_foreground())
    });
    Some(window)
}

pub fn window_of(app: &App) -> Option<Window> {
    windows_of(app.pid())
        .into_iter()
        .find(|w| w.title() == TITLE)
}

/// Clicks something that has a name only: a tree row (`GET name`), a menu entry, a segment.
#[track_caller]
pub fn click_named(desk: &Desk, window: &Window, name: &str) {
    let element = window.item(name);
    window.click_element(desk, &element, name);
}

/// Clicks a field and types into it.
#[track_caller]
pub fn type_into(desk: &Desk, window: &Window, field: &str, text: &str) {
    let element = window.field(field);
    window.click_element(desk, &element, field);
    window.type_text(desk, text);
}

/// Clicks the request in the tree and waits for the tab to show it.
#[track_caller]
pub fn open_request(desk: &Desk, window: &Window, row: &str, url_end: &str) {
    click_named(desk, window, row);
    e2e::wait_until("the request in the tab", || {
        window
            .try_element("http-url")
            .and_then(|e| e.value())
            .is_some_and(|url| url.ends_with(url_end))
    });
}

#[track_caller]
pub fn send(desk: &Desk, window: &Window) {
    window.press(desk, Modifiers::CTRL, VK_ENTER);
}

/// Waits for the words of the status block: `200 OK`, `Waiting`, the title of an error.
#[track_caller]
pub fn wait_status(window: &Window, words: &str) {
    wait_name(window, "http-status", words);
}

/// Time for something that must not happen; the time is what is tested.
pub fn let_pass() {
    thread::sleep(Duration::from_secs(1));
}

/// RFC 4648, for the Basic header.
pub fn base64(bytes: &[u8]) -> String {
    const SET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let mut word = [0u8; 3];
        word[..chunk.len()].copy_from_slice(chunk);
        let bits = u32::from_be_bytes([0, word[0], word[1], word[2]]);
        for at in 0..4 {
            if at <= chunk.len() {
                let six = (bits >> (18 - 6 * at)) & 63;
                out.push(char::from(SET[six as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}
