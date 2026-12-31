//! CF-05 (compare two files) and CF-06 (compare as JSON), from the spec's scenarios.

use e2e::{App, Desk, wait_until};
use tt_win::input::Modifiers;

use crate::color_picker_support::keep_clipboard;
use crate::common::{VK_ESCAPE, wait_name};
use crate::compare_format_support::*;
use crate::converter_support::retype;

/// 30 lines; the changed ones are far enough apart for a run to be collapsed.
pub fn lines(changed: &[usize]) -> String {
    (1..=30)
        .map(|n| {
            let tag = if changed.contains(&n) { "new" } else { "old" };
            format!("TT-CF line {n:02} {tag}\n")
        })
        .collect()
}

/// The side by side name of a changed line.
fn changed_row(line: usize, left: &str, right: &str) -> String {
    format!(
        "Changed. Left line {line}: TT-CF line {line:02} {left}. \
         Right line {line}: TT-CF line {line:02} {right}"
    )
}

#[test]
#[ignore = "uses the real desktop"]
fn cf05_compare_files() {
    let Some(desk) = Desk::acquire("CF-05") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let files = folder();
    let left = file(&files, "left.txt", lines(&[]).as_bytes());
    let right = file(&files, "right.txt", lines(&[2, 25]).as_bytes());
    let app = App::launch("CF-05", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    window.click(&desk, "cf-tab-compare");
    open_file(&desk, &app, &window, "cf-left-open", &left);
    open_file(&desk, &app, &window, "cf-right-open", &right);
    window.click(&desk, "cf-compare");
    wait_name(&window, "cf-status", "2 changes · +2 −2");
    wait_row(&window, "Change 1 of 2");
    wait_row(&window, &changed_row(2, "old", "new"));
    // 16 lines between the changes are hidden
    wait_row(&window, "16 unchanged lines");
    assert!(!window.shows("TT-CF line 14"), "a collapsed line is shown");

    for (button, place) in [
        ("cf-next-change", "Change 2 of 2"),
        ("cf-next-change", "Change 1 of 2"),
        ("cf-prev-change", "Change 2 of 2"),
    ] {
        window.click(&desk, button);
        wait_row(&window, place);
    }

    // the switches are in the Options menu; Esc closes it and nothing else
    window.click(&desk, "cf-options");
    window.click(&desk, "menu-collapse");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    wait_row(&window, "TT-CF line 14");
    assert!(!window.shows("unchanged lines"), "still collapsed");

    window.click(&desk, "cf-diff-unified");
    wait_until("Unified to be chosen", || {
        window.element("cf-diff-unified").selected() == Some(true)
    });
    window.click(&desk, "cf-prev-change");
    wait_row(&window, "Removed. Left line 2: TT-CF line 02 old");
    wait_row(&window, "Added. Right line 2: TT-CF line 02 new");
    assert!(!window.shows("Changed. Left line 2"), "still side by side");

    window.click(&desk, "cf-diff-side");
    window.click(&desk, "cf-swap");
    wait_row(&window, &changed_row(2, "new", "old"));

    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    window.element("cf-left-open");
    open_file(&desk, &app, &window, "cf-left-open", &left);
    open_file(&desk, &app, &window, "cf-right-open", &left);
    window.click(&desk, "cf-compare");
    wait_name(&window, "cf-status", "The two sides are identical.");
}

#[test]
#[ignore = "uses the real desktop"]
fn cf06_compare_as_json() {
    let Some(desk) = Desk::acquire("CF-06") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let app = App::launch("CF-06", &settings(""));
    let Some(window) = open_from_tray(&desk, &app) else {
        return;
    };
    window.click(&desk, "cf-tab-compare");
    retype(&desk, &window, "cf-left", r#"{"a":1,"b":"TT-CF"}"#);
    retype(&desk, &window, "cf-right", r#"{"b":"TT-CF","a":1}"#);
    // as text the order of the keys is a change
    window.click(&desk, "cf-compare");
    wait_name(&window, "cf-status", "1 change · +1 −1");
    window.click(&desk, "cf-options");
    window.click(&desk, "menu-as-json");
    window.press(&desk, Modifiers::NONE, VK_ESCAPE);
    // equal only because of the option: the texts differ
    wait_name(
        &window,
        "cf-status",
        "No differences with the current options.",
    );
    wait_row(&window, "Compared as JSON");

    window.click(&desk, "cf-stage-inputs");
    retype(&desk, &window, "cf-right", r#"{"b":"TT-CF","a":2}"#);
    window.click(&desk, "cf-compare");
    wait_name(&window, "cf-status", "1 change · +1 −1");
    wait_row(&window, "Right line 2:   \"a\": 2");
}
