//! What a result shows: changes, gaps, views, JSON compare and copies (AC-06, AC-10, AC-12).

use slint::platform::Key;

use super::*;
use crate::ui::{ViewerEvent, ViewerEventKind};

/// Three changes, far apart.
fn three() -> Setup {
    let left = numbered(60, &[]);
    let right = numbered(60, &[(5, "five"), (30, "thirty"), (55, "fifty five")]);
    let setup = opened();
    paste(&setup, "cf-left-paste", &left);
    paste(&setup, "cf-right-paste", &right);
    setup.click("cf-compare");
    setup
}

#[test]
fn counts_and_next_and_previous_wrap() {
    let setup = three();
    assert_eq!(status(&setup), "3 changes · +3 −3");
    assert_eq!(change(&setup), "Change 1 of 3");
    for expected in ["Change 2 of 3", "Change 3 of 3", "Change 1 of 3"] {
        setup.key(&[], Key::F8);
        assert_eq!(change(&setup), expected);
    }
    setup.key(&[Key::Shift], Key::F8);
    assert_eq!(change(&setup), "Change 3 of 3");
    // the caret is on that change
    assert_eq!(copied(&setup), "line 55");
    setup.click("cf-next-change");
    assert_eq!(copied(&setup), "line 5");
    setup.click("cf-prev-change");
    assert_eq!(change(&setup), "Change 3 of 3");
}

#[test]
fn compare_puts_the_caret_on_the_first_change() {
    let setup = three();
    assert_eq!(data(&setup, |d| d.get_diff_focus_serial()), 1);
    assert_eq!(copied(&setup), "line 5");
}

#[test]
fn gaps_open_by_click_and_by_enter() {
    let setup = three();
    let has = |setup: &Setup, row: &str| rows(setup).iter().any(|r| r == row);
    let at = rows(&setup)
        .iter()
        .position(|r| r == "18 unchanged lines")
        .expect("a gap");
    assert!(!has(&setup, "Line 15: line 14"));
    // 20 px rows
    let press = ViewerEvent {
        kind: ViewerEventKind::Press,
        x: 100.0,
        y: 20.0 * at as f32 + 10.0,
        ..Default::default()
    };
    act(&setup, |d| {
        d.invoke_diff_event(press);
    });
    assert!(has(&setup, "Line 15: line 14"), "{:?}", rows(&setup));
    // the second change, then down to the gap below it
    setup.key(&[], Key::F8);
    for _ in 0..4 {
        viewer_key(&setup, Key::DownArrow, false, false);
    }
    viewer_key(&setup, Key::Return, false, false);
    assert!(has(&setup, "Line 40: line 39"), "{:?}", rows(&setup));
    // turning collapsing off shows every line, and on again folds them
    act(&setup, |d| d.invoke_collapse_requested(false));
    assert!(!rows(&setup).iter().any(|r| r.ends_with("unchanged lines")));
    act(&setup, |d| d.invoke_collapse_requested(true));
    assert!(rows(&setup).iter().any(|r| r.ends_with("unchanged lines")));
}

#[test]
fn going_to_a_hidden_line_opens_its_gap() {
    let setup = three();
    let go = ViewerEvent {
        kind: ViewerEventKind::GoTo,
        text: "18".into(),
        ..Default::default()
    };
    act(&setup, |d| {
        d.invoke_diff_event(go);
    });
    assert_eq!(copied(&setup), "line 17");
}

#[test]
fn identical_and_equal_by_options_are_told_apart_and_not_folded() {
    let text = numbered(20, &[]);
    let setup = opened();
    paste(&setup, "cf-left-paste", &text);
    paste(&setup, "cf-right-paste", &text);
    setup.click("cf-compare");
    assert_eq!(status(&setup), "The two sides are identical.");
    assert_eq!(data(&setup, |d| d.get_status_kind()), 1);
    assert_eq!(change(&setup), "");
    assert!(!data(&setup, |d| d.get_can_step()));
    assert_eq!(rows(&setup).len(), 20);
    setup.key(&[], Key::F8);
    assert_eq!(change(&setup), "");
}

#[test]
fn unified_view_names_both_sides_and_copies_what_is_shown() {
    let setup = compared("a\nb\nc\n", "a\nB\nc\n");
    act(&setup, |d| d.invoke_view_requested(1));
    let rows = rows(&setup);
    assert!(
        rows.iter()
            .any(|r| r.starts_with("Removed. Left line 2: b")),
        "{rows:?}"
    );
    assert!(
        rows.iter().any(|r| r.starts_with("Added. Right line 2: B")),
        "{rows:?}"
    );
    viewer_key(&setup, "a", false, true);
    assert_eq!(copied(&setup), "a\nb\nB\nc");
}

/// AC-10: a side of the diff copies its source, across wrapped lines, tabs, CJK, emoji and
/// hidden lines.
#[test]
fn copy_from_a_side_is_the_source() {
    let long = format!("\tdài {}漢字 😀 end", "word ".repeat(80));
    let left = numbered(60, &[(2, &long), (30, "mid")]);
    let right = numbered(60, &[(2, "short"), (30, "MID")]);
    let setup = opened();
    paste(&setup, "cf-left-paste", &left);
    paste(&setup, "cf-right-paste", &right);
    setup.click("cf-compare");
    viewer_key(&setup, "a", false, true);
    assert_eq!(copied(&setup), left);
    // the wrapped line alone, by Shift+End over its visual rows
    viewer_key(&setup, Key::Home, false, true);
    viewer_key(&setup, Key::DownArrow, false, false);
    viewer_key(&setup, Key::DownArrow, false, false);
    viewer_key(&setup, Key::Home, false, false);
    let mut selected = String::new();
    for _ in 0..30 {
        viewer_key(&setup, Key::RightArrow, true, false);
        selected = copied(&setup);
        if selected.ends_with('\n') || selected == long {
            break;
        }
    }
    assert!(
        long.starts_with(&selected) && !selected.is_empty(),
        "{selected}"
    );
    viewer_key(&setup, Key::Home, false, true);
    for _ in 0..40 {
        viewer_key(&setup, Key::DownArrow, true, false);
    }
    let across = copied(&setup);
    assert!(left.starts_with(&across), "{across}");
    assert!(
        across.contains("line 20\n"),
        "hidden lines are in: {across}"
    );
}

#[test]
fn compare_as_json_labels_the_canonical_text() {
    let setup = compared(r#"{"b":1,"a":[2,3]}"#, r#"{ "a": [2, 3], "b": 1 } // c"#);
    act(&setup, |d| d.invoke_as_json_requested(true));
    assert_eq!(status(&setup), "No differences with the current options.");
    assert_eq!(
        data(&setup, |d| d.get_note()),
        "Compared as JSON: keys sorted, comments dropped."
    );
    act(&setup, |d| d.invoke_as_json_requested(false));
    assert_eq!(data(&setup, |d| d.get_note()), "");
}

#[test]
fn compare_as_json_counts_duplicates_and_keeps_the_other_options() {
    let setup = compared(r#"{"a":1,"a":2,"k":"X"}"#, r#"{"k":"x","a":1,"a":2}"#);
    act(&setup, |d| d.invoke_as_json_requested(true));
    assert_eq!(status(&setup), "1 change · +1 −1");
    assert!(
        data(&setup, |d| d.get_note()).contains("Duplicate keys: 1 on the left, 1 on the right.")
    );
    act(&setup, |d| d.invoke_ignore_case_requested(true));
    assert_eq!(status(&setup), "No differences with the current options.");
}

#[test]
fn invalid_json_stays_on_the_inputs_and_goes_to_the_error() {
    let setup = compared("[1]", "[1,\n 2 3]");
    act(&setup, |d| d.invoke_as_json_requested(true));
    assert_eq!(stage(&setup), 0);
    assert_eq!(data(&setup, |d| d.get_status_kind()), 2);
    assert!(
        status(&setup).starts_with("Right isn't valid JSON: Line 2, column "),
        "{}",
        status(&setup)
    );
    assert!(setup.find("cf-go-to-error").is_some());
    setup.key(&[], Key::F4);
    assert!(data(&setup, |d| d.get_right_caret()) > 0);
    type_side(&setup, "cf-right", "[1]");
    setup.click("cf-compare");
    assert_eq!(status(&setup), "The two sides are identical.");
}

#[test]
fn only_two_sides_of_one_format_are_coloured() {
    let setup = opened();
    let coloured = |left: &str, right: &str| {
        setup.click("cf-stage-inputs");
        type_side(&setup, "cf-left", left);
        type_side(&setup, "cf-right", right);
        setup.click("cf-compare");
        let view = data(&setup, |d| d.get_diff_view());
        let row = slint::Model::row_data(&view.rows, 0).expect("a row");
        slint::Model::iter(&row.left.runs).any(|run| run.ink != 0)
    };
    assert!(coloured("[1]", "[2]"));
    assert!(coloured("<a/>", "<b/>"));
    assert!(!coloured("[1]", "<a/>"));
    assert!(!coloured("[server]\nport = 1 x", "[server]\nport = 2 x"));
}

#[test]
fn too_many_lines_give_the_limit() {
    let setup = opened();
    paste(&setup, "cf-left-paste", &"x\n".repeat(200_001));
    setup.click("cf-compare");
    assert_eq!(
        status(&setup),
        "Too many lines to compare. The limit is 200,000."
    );
    assert_eq!(stage(&setup), 0);
}
