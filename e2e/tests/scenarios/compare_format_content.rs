//! CF-04 (tree), CF-07 (private content), CF-08 (encodings and Save as) and CF-09 (copy from
//! the viewer), from the spec's scenarios.
//!
//! What the tool copies is a normal clipboard entry, so the copies of CF-04 and CF-09 need
//! `TINYTOYS_E2E_HISTORY=1` and are deleted right after, one at a time; without it only the
//! copy steps are left out, and reported as skipped.

use std::fs;

use e2e::{App, Desk, dialogs_of, notices_of, wait_until};
use tt_win::clipboard::Item;
use tt_win::input::Modifiers;

use crate::advanced_copy::{put, put_private, wait_notice};
use crate::color_picker_copy::Copies;
use crate::color_picker_support::keep_clipboard;
use crate::common::{VK_ESCAPE, VK_TAB, wait_name, wait_value};
use crate::compare_format_support::*;
use crate::converter_support::{CTRL, KEY_A, retype, wait_focus};
use crate::desk_notes_clipboard::files_holding;

#[test]
#[ignore = "uses the real desktop"]
fn cf04_tree() {
    let Some(desk) = Desk::acquire("CF-04") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("CF-04", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    let json = r#"{"items":[{"first name":"TT-CF","n":1.50}]}"#;
    retype(&desk, &window, "cf-input", json);
    wait_name(&window, "cf-status", "Valid JSON");
    window.click(&desk, "cf-view-tree");
    retype(&desk, &window, "cf-tree-search", "first name");
    wait_name(&window, "cf-tree-count", "1 of 1");
    // the hit's parents were opened and the hit selected
    wait_row(&window, r#"first name: "TT-CF". Selected"#);

    let Some((_copied, copies)) = Copies::new(&desk) else {
        return;
    };
    let path = r#"$.items[0]["first name"]"#;
    if copies.copy(path, || window.click(&desk, "cf-copy-path")) {
        // the text of a string, without quotes
        let _ = copies.copy("TT-CF", || window.click(&desk, "cf-copy-value"));
    }
}

#[test]
#[ignore = "uses the real desktop"]
fn cf07_private_content() {
    let Some(desk) = Desk::acquire("CF-07") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let secret = "TT-CF-PRIVATE-7d20";
    let app = App::launch("CF-07", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    let typed = "[1]";
    retype(&desk, &window, "cf-input", typed);
    wait_name(&window, "cf-status", "Valid JSON");

    put_private(vec![Item::Text(secret.to_owned())]);
    let refused = |id: &str, kept: &str, act: &dyn Fn()| {
        wait_until("the notice before to go", || {
            notices_of(app.pid()).is_empty()
        });
        act();
        wait_notice(&app, "Private content isn't shown here.");
        // a notice takes no keyboard; the window may still have to get it back
        window.activate(&desk);
        wait_value(&window, id, kept);
        assert!(!window.shows(secret), "private content is shown");
    };
    refused("cf-input", typed, &|| window.click(&desk, "cf-paste"));
    window.click(&desk, "cf-input");
    wait_focus(&window, "cf-input");
    let keys = [(CTRL, 0x56), (SHIFT, 0x2D), (CTRL_SHIFT, 0x56)];
    for (modifiers, key) in keys {
        refused("cf-input", typed, &|| window.press(&desk, modifiers, key));
    }
    // the same routes on both sides of Compare
    window.press(&desk, CTRL, VK_TAB);
    for (side, button) in [("cf-left", "cf-left-paste"), ("cf-right", "cf-right-paste")] {
        refused(side, "", &|| window.click(&desk, button));
        window.click(&desk, side);
        wait_focus(&window, side);
        for (modifiers, key) in keys {
            refused(side, "", &|| window.press(&desk, modifiers, key));
        }
    }
    window.press(&desk, CTRL, VK_TAB);
    assert!(!app.log().contains(secret), "private content is logged");
    assert_eq!(files_holding(app.data_dir(), secret), 0, "settings or logs");

    // the same routes do paste what is not private, so the refusals above mean something
    put(vec![Item::Text("TT-CF-PUBLIC".to_owned())]);
    window.click(&desk, "cf-input");
    wait_focus(&window, "cf-input");
    window.press(&desk, CTRL, KEY_A);
    window.press(&desk, CTRL, 0x56);
    wait_value(&window, "cf-input", "TT-CF-PUBLIC");
}

const CTRL_SHIFT: Modifiers = Modifiers {
    shift: true,
    ..CTRL
};

fn utf16(text: &str) -> Vec<u8> {
    let units = std::iter::once(0xFEFF).chain(text.encode_utf16());
    units.flat_map(u16::to_le_bytes).collect()
}

#[test]
#[ignore = "uses the real desktop"]
fn cf08_encodings_and_save_as() {
    let Some(desk) = Desk::acquire("CF-08") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let files = folder();
    let good = file(&files, "u16.json", &utf16(r#"{"k":"TT-CF é"}"#));
    let bad = file(&files, "bad.json", b"{\"k\":\"\xff\xfe TT-CF\"}");
    let kept = b"TT-CF keep me".to_vec();
    let existing = file(&files, "out.json", &kept);
    let app = App::launch("CF-08", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    open_file(&desk, &app, &window, "cf-open", &good);
    wait_row(&window, "Line 2:   \"k\": \"TT-CF é\"");
    let input = window.element("cf-input").value();

    open_file(&desk, &app, &window, "cf-open", &bad);
    wait_notice(&app, "This file isn't readable text.");
    window.activate(&desk);
    assert_eq!(window.element("cf-input").value(), input, "input replaced");

    // No keeps the file
    window.click(&desk, "cf-save-as");
    let save = answer_dialog(&desk, &app, &existing);
    wait_dialog(&app, "CommandButton_7")
        .element("CommandButton_7")
        .invoke();
    wait_until("the question to close", || dialogs_of(app.pid()).len() == 1);
    assert_eq!(fs::read(&existing).expect("read"), kept, "replaced on No");
    // Cancel
    wait_until("the save dialog in front", || save.target().is_foreground());
    save.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_dialogs_closed(&app);
    assert_eq!(
        fs::read(&existing).expect("read"),
        kept,
        "replaced on Cancel"
    );

    // Yes replaces it, in the encoding of the opened file
    window.activate(&desk);
    ask_for_dialog(&desk, &app, &window, "cf-save-as");
    answer_dialog(&desk, &app, &existing);
    wait_dialog(&app, "CommandButton_6")
        .element("CommandButton_6")
        .invoke();
    wait_dialogs_closed(&app);
    let expected = utf16("{\r\n  \"k\": \"TT-CF é\"\r\n}");
    wait_until("the formatted UTF-16 file", || {
        fs::read(&existing).is_ok_and(|bytes| bytes.starts_with(&expected))
    });
    let opened = fs::read(&good).expect("read");
    assert_eq!(
        opened,
        utf16(r#"{"k":"TT-CF é"}"#),
        "the opened file changed"
    );
    let left: Vec<_> = fs::read_dir(files.path()).expect("folder").collect();
    assert_eq!(left.len(), 3, "a temporary file stayed");
}

#[test]
#[ignore = "uses the real desktop"]
fn cf09_copy_from_the_result() {
    let Some(desk) = Desk::acquire("CF-09") else {
        return;
    };
    let Some((_clipboard, copies)) = Copies::new(&desk) else {
        return;
    };
    let app = App::launch("CF-09", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    retype(&desk, &window, "cf-input", r#"{"a":"TT-CF 漢😀","b":2}"#);
    wait_row(&window, "Line 3:   \"b\": 2");

    window.click(&desk, "cf-result");
    window.press(&desk, CTRL, VK_HOME);
    window.press(&desk, Modifiers::NONE, VK_DOWN);
    window.press(&desk, Modifiers::NONE, VK_HOME);
    window.press(&desk, SHIFT, VK_DOWN);
    window.press(&desk, SHIFT, VK_END);
    let selected = "  \"a\": \"TT-CF 漢😀\",\r\n  \"b\": 2";
    if !copies.copy(selected, || window.press(&desk, CTRL, KEY_C)) {
        return;
    }
    let all = format!("{{\r\n{selected}\r\n}}");
    let _ = copies.copy(&all, || window.click(&desk, "cf-copy-result"));
    wait_value(&window, "cf-input", r#"{"a":"TT-CF 漢😀","b":2}"#);
}
