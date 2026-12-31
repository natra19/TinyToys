//! HC-14: import a cURL command and a Postman file, and read the report.
//!
//! The tool is registered only while the app's switch for unfinished tools is on; this scenario
//! needs such a build. New collections go into the scenario's own folder, nothing is sent and
//! the clipboard is not touched.

use std::fs;

use e2e::{App, Desk, open_tool_from_tray, wait_for, wait_until, windows_of};
use tt_win::input::Modifiers;

use crate::common::{NO_SHELL_HOTKEYS, SETTINGS, wait_name, wait_value};
use crate::compare_format_support::{answer_dialog, ask_for_dialog, wait_dialogs_closed};

const TITLE: &str = "HTTP Client";
const VK_ESCAPE: u16 = 0x1B;

const POSTMAN: &str = r#"{
  "info": {"name": "TT-HC14", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
  "item": [{"name": "TT-HC14 one",
    "event": [{"listen": "test", "script": {"exec": ["pm.test()"]}}],
    "request": {"method": "GET", "url": "http://127.0.0.1:9/one",
      "header": [{"key": "Authorization", "value": "Bearer TT-HC14-SECRET"}]}}]
}"#;

#[test]
#[ignore = "uses the real desktop"]
fn hc14_import() {
    let Some(desk) = Desk::acquire("HC-14") else {
        return;
    };
    let folder = tempfile::Builder::new()
        .prefix("tt-hc-")
        .tempdir()
        .expect("temporary folder");
    let source = folder.path().join("shop.postman_collection.json");
    fs::write(&source, POSTMAN).expect("test file");
    let collections = folder.path().join("collections");
    let settings = format!(
        "{SETTINGS}{NO_SHELL_HOTKEYS}\n[http_client]\nenabled = true\ncollections_folder = '{}'\n",
        collections.display()
    );
    let app = App::launch("HC-14", &settings);
    if !open_tool_from_tray(&desk, app.pid(), "http-client", "open-http-client") {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    }
    let window = wait_for("HTTP Client with the keyboard", || {
        windows_of(app.pid())
            .into_iter()
            .find(|w| w.title() == TITLE && w.target().is_foreground())
    });

    // a cURL command opens an unsaved tab
    window.click(&desk, "http-import");
    window.click(&desk, "http-import-text");
    window.type_text(&desk, "curl http://127.0.0.1:9/tt-hc14 --retry 3");
    // the preview's note comes a moment after the typing and moves the buttons of the
    // centred dialog: a person reads it, then clicks
    wait_until("the note in the dialog", || {
        window.shows("--retry is not supported")
    });
    window.click(&desk, "http-import-run");
    wait_value(&window, "http-url", "http://127.0.0.1:9/tt-hc14");
    wait_name(&window, "http-message", "--retry");

    // a Postman file becomes a collection, and the report says what was left out
    window.click(&desk, "http-import");
    window.click(&desk, "http-import-postman");
    ask_for_dialog(&desk, &app, &window, "http-import-source");
    answer_dialog(&desk, &app, &source);
    wait_dialogs_closed(&app);
    window.click(&desk, "http-import-run");
    wait_name(&window, "http-dlg-title", "Imported with");
    wait_name(&window, "http-dlg-body", "1 request is now in TT-HC14.");
    wait_until("the script line", || {
        window.shows("TinyToys never runs scripts.")
    });
    let made = collections.join("tt-hc14");
    for file in ["collection.toml", "tt-hc14-one.toml"] {
        let text = fs::read_to_string(made.join(file)).expect("written");
        assert!(!text.contains("TT-HC14-SECRET"), "a secret is in {file}");
    }

    window.click(&desk, "http-report-open");
    wait_until("the collection in the tree", || window.shows("TT-HC14 one"));
    window.click(&desk, "http-import");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_until("the dialog to close", || {
        window.try_element("http-import-run").is_none()
    });
}
