//! CF-01 (format), CF-02 (errors) and CF-03 (one file per format), from the spec's scenarios.
//! None of them copies.

use e2e::{App, Desk};
use tt_win::input::Modifiers;

use crate::color_picker_support::keep_clipboard;
use crate::common::{wait_name, wait_value};
use crate::compare_format_support::*;
use crate::converter_support::{retype, wait_focus};

/// A duplicate key and a number whose text a value type would change.
pub const JSON: &str = r#"{"b":1.50,"b":2,"n":"TT-CF"}"#;

#[test]
#[ignore = "uses the real desktop"]
fn cf01_format() {
    let Some(desk) = Desk::acquire("CF-01") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("CF-01", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    retype(&desk, &window, "cf-input", JSON);
    wait_value(&window, "cf-input", JSON);
    wait_name(&window, "cf-status", "Valid JSON · 5 lines");
    wait_value(&window, "cf-format", "Auto (JSON)");
    for row in [
        "Line 2:   \"b\": 1.50,",
        "Line 3:   \"b\": 2,",
        "Line 4:   \"n\": \"TT-CF\"",
    ] {
        wait_row(&window, row);
    }
    wait_name(&window, "cf-duplicates", "1 duplicate key");
    window.click(&desk, "cf-duplicates");
    wait_row(&window, "Duplicate key \"b\" at line 1");

    window.click(&desk, "cf-mode-minify");
    wait_name(&window, "cf-status", "Valid JSON · 1 line");
    wait_row(&window, &format!("Line 1: {JSON}"));
}

#[test]
#[ignore = "uses the real desktop"]
fn cf02_error_position() {
    let Some(desk) = Desk::acquire("CF-02") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("CF-02", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    // characters that take two to four bytes stand before the trailing comma, so that a column
    // counted in bytes would land elsewhere
    let broken = "[\"é漢😀\",]";
    let fixed = "[\"é漢😀\"]";
    let error = "Line 1, column 7: ";
    retype(&desk, &window, "cf-input", broken);
    wait_name(&window, "cf-status", error);
    wait_row(&window, "Fix the input to see a result.");
    assert!(
        !window.element("cf-copy-result").is_enabled(),
        "stale output"
    );

    for by_button in [true, false] {
        // the caret starts somewhere else
        window.press(&desk, Modifiers::NONE, VK_HOME);
        if by_button {
            window.click(&desk, "cf-go-to-error");
        } else {
            window.press(&desk, Modifiers::NONE, VK_F4);
        }
        wait_focus(&window, "cf-input");
        window.press(&desk, Modifiers::NONE, VK_DELETE);
        wait_value(&window, "cf-input", fixed);
        wait_name(&window, "cf-status", "Valid JSON");
        if by_button {
            retype(&desk, &window, "cf-input", broken);
            wait_name(&window, "cf-status", error);
        }
    }
}

/// Name, content, the format's name and a row the formatted result must have.
const FILES: [(&str, &str, &str, &str); 6] = [
    (
        "a.json",
        r#"{"k":"TT-CF"}"#,
        "JSON",
        "Line 2:   \"k\": \"TT-CF\"",
    ),
    (
        "a.jsonc",
        "{// TT-CF\n\"k\":1}",
        "JSONC",
        "Line 2:   \"k\": 1",
    ),
    (
        "a.xml",
        "<a><b>TT-CF</b></a>",
        "XML",
        "Line 2:   <b>TT-CF</b>",
    ),
    ("a.yaml", "k:\n    - TT-CF\n", "YAML", "Line 2:   - TT-CF"),
    ("a.toml", "k=\"TT-CF\"\n", "TOML", "Line 1: k = \"TT-CF\""),
    (
        "a.sql",
        "select a from tt_cf where b=1",
        "SQL",
        "Line 1: select",
    ),
];

#[test]
#[ignore = "uses the real desktop"]
fn cf03_one_file_per_format() {
    let Some(desk) = Desk::acquire("CF-03") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let files = folder();
    let app = App::launch("CF-03", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    for (name, content, format, row) in FILES {
        let path = file(&files, name, content.as_bytes());
        open_file(&desk, &app, &window, "cf-open", &path);
        wait_value(&window, "cf-format", &format!("Auto ({format})"));
        wait_row(&window, row);
    }
}
