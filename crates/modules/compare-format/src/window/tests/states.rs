//! What each input gives.

use tt_core::Module;
use tt_core::settings::OutputView;

use crate::module::tests::Setup;
use crate::window::TimerKind;

#[test]
fn empty_window_shows_the_placeholders() {
    let setup = Setup::opened();
    assert_eq!(setup.data(|d| d.get_message()), "The result appears here.");
    assert_eq!(setup.status(), "No input");
    assert!(!setup.data(|d| d.get_ready()));
    assert!(setup.element("cf-input").accessible_value().is_some());
}

#[test]
fn typing_is_validated_after_the_pause_only() {
    let setup = Setup::opened();
    setup.type_only("{\"a\":1.50}");
    assert_eq!(setup.status(), "");
    assert_eq!(
        setup
            .desktop
            .armed(TimerKind::Validate)
            .map(|d| d.as_millis()),
        Some(300)
    );
    setup.validate();
    assert_eq!(setup.status(), "Valid JSON · 3 lines");
    assert_eq!(setup.data(|d| d.get_size()), "10 bytes");
    setup.click("cf-copy-result");
    assert_eq!(setup.desktop.copies.borrow()[0], "{\r\n  \"a\": 1.50\r\n}");
}

#[test]
fn a_result_of_older_input_cannot_be_copied_or_saved() {
    let setup = Setup::opened();
    setup.enter("[1]");
    assert!(setup.data(|d| d.get_ready()));
    setup.type_only("[1,");
    assert!(!setup.data(|d| d.get_ready()));
    setup.click("cf-copy-result");
    assert!(setup.desktop.copies.borrow().is_empty());
    setup.validate();
    assert_eq!(setup.data(|d| d.get_result()), 0);
}

#[test]
fn a_stale_job_is_dropped() {
    let setup = Setup::opened();
    setup.type_only("[1]");
    setup.desktop.fire(TimerKind::Validate);
    setup.type_only("[2]");
    setup.validate();
    setup.click("cf-copy-result");
    assert_eq!(setup.desktop.copies.borrow()[0], "[\r\n  2\r\n]");
}

#[test]
fn errors_give_the_character_column_and_go_there() {
    let setup = Setup::opened();
    // CJK and an emoji before the error, on the second line
    let text = "{\n\"漢字😀\": 1,}";
    setup.enter(text);
    assert_eq!(setup.data(|d| d.get_status_kind()), 2);
    assert!(
        setup.status().starts_with("Line 2, column "),
        "{}",
        setup.status()
    );
    assert_eq!(setup.data(|d| d.get_message()), setup.status().as_str());
    assert_eq!(
        setup.data(|d| d.get_hint()),
        "Fix the input to see a result."
    );
    assert!(!setup.data(|d| d.get_ready()));
    let column: usize = setup.status()["Line 2, column ".len()..]
        .split(':')
        .next()
        .and_then(|n| n.parse().ok())
        .expect("a column");
    setup.click("cf-go-to-error");
    let caret = setup.data(|d| d.get_input_caret()) as usize;
    let before = text[2..caret].chars().count();
    assert_eq!(before + 1, column);
}

#[test]
fn unknown_text_asks_for_a_format_and_the_choice_wins_until_clear() {
    let setup = Setup::opened();
    setup.enter("just words");
    assert_eq!(setup.data(|d| d.get_message()), "Choose a format.");
    // SQL
    setup.data(|d| d.invoke_format_requested(6));
    setup.settle();
    assert_eq!(setup.status(), "SQL is not checked. · 1 line");
    assert!(!setup.data(|d| d.get_mode_enabled()), "no SQL minify");
    assert!(!setup.data(|d| d.get_view_enabled()), "no SQL tree");
    setup.enter("[1]");
    assert_eq!(setup.data(|d| d.get_format()), 6);
    setup.click("cf-clear");
    assert_eq!(setup.data(|d| d.get_format()), 0);
    setup.enter("[1]");
    assert_eq!(setup.status(), "Valid JSON · 3 lines");
    let formats = setup.data(|d| d.get_formats());
    assert_eq!(
        slint::Model::row_data(&formats, 0).as_deref(),
        Some("Auto (JSON)")
    );
}

#[test]
fn yaml_has_no_tab_and_no_minify() {
    let setup = Setup::opened_with(|s| s.compare_format.indent = tt_core::settings::Indent::Tab);
    setup.enter("a:\n - 1\n");
    assert_eq!(setup.data(|d| slint::Model::row_count(&d.get_indents())), 2);
    assert_eq!(setup.data(|d| d.get_indent()), 0);
    assert!(!setup.data(|d| d.get_mode_enabled()));
    assert!(setup.data(|d| d.get_ready()), "{}", setup.status());
}

#[test]
fn minify_and_indent_run_at_once_and_indent_is_remembered() {
    let setup = Setup::opened();
    setup.enter("[1, 2]");
    setup.click("cf-mode-minify");
    setup.click("cf-copy-result");
    assert_eq!(setup.desktop.copies.borrow()[0], "[1,2]");
    setup.click("cf-mode-beautify");
    setup.data(|d| d.invoke_indent_requested(2));
    setup.settle();
    setup.click("cf-copy-result");
    assert_eq!(setup.desktop.copies.borrow()[1], "[\r\n\t1,\r\n\t2\r\n]");
    assert_eq!(
        setup.host.settings.borrow().compare_format.indent,
        tt_core::settings::Indent::Tab
    );
}

#[test]
fn duplicate_keys_are_counted_and_listed_on_demand() {
    let setup = Setup::opened();
    setup.enter("{\n\"b\":1,\"b\":2,\"b\":3}");
    assert_eq!(setup.data(|d| d.get_duplicates()), "2 duplicate keys");
    assert!(!setup.data(|d| d.get_duplicates_open()));
    setup.click("cf-duplicates");
    assert!(setup.data(|d| d.get_duplicates_open()));
    let rows = setup.data(|d| d.get_duplicate_rows());
    assert_eq!(slint::Model::row_count(&rows), 2);
    assert_eq!(
        slint::Model::row_data(&rows, 0).map(|r| r.text).as_deref(),
        Some("Duplicate key \"b\" at line 2, column 7 (first at line 2)")
    );
}

#[test]
fn a_doctype_is_a_warning_and_has_no_tree() {
    let mut setup = Setup::opened();
    setup.enter("<!DOCTYPE a><a><b/></a>");
    assert_eq!(setup.data(|d| d.get_status_kind()), 3);
    assert!(setup.status().starts_with("DOCTYPE isn't supported"));
    assert!(setup.data(|d| d.get_ready()), "beautify still works");
    setup.click("cf-view-tree");
    assert_eq!(setup.data(|d| d.get_result()), 0);
    assert!(setup.data(|d| d.get_message()).starts_with("DOCTYPE"));
    assert!(setup.data(|d| d.get_ready()), "copy still gives the text");
    setup.module.stop();
}

#[test]
fn limits_give_their_message() {
    let setup = Setup::opened();
    setup.enter(&format!("{}{}", "[".repeat(501), "]".repeat(501)));
    assert_eq!(setup.status(), "Nested too deeply (limit 500).");
    assert_eq!(setup.data(|d| d.get_hint()), "");
}

#[test]
fn working_appears_after_a_wait_and_cancel_leaves_nothing_old() {
    let setup = Setup::opened();
    setup.enter("[1]");
    setup.type_only("[2]");
    setup.desktop.fire(TimerKind::Validate);
    setup.turn();
    assert_eq!(
        setup
            .desktop
            .armed(TimerKind::Working)
            .map(|d| d.as_millis()),
        Some(150)
    );
    assert!(setup.find("cf-cancel").is_none());
    setup.desktop.fire(TimerKind::Working);
    setup.turn();
    assert_eq!(setup.status(), "Working…");
    assert_eq!(
        setup.data(|d| d.get_result()),
        1,
        "the old result stays, dimmed"
    );
    assert!(!setup.data(|d| d.get_ready()));
    setup
        .element("cf-cancel")
        .invoke_accessible_default_action();
    setup.settle();
    assert_eq!(setup.status(), "Cancelled.");
    assert_eq!(setup.data(|d| d.get_result()), 0);
    assert!(setup.find("cf-cancel").is_none());
}

#[test]
fn the_tree_view_is_remembered_and_built_when_asked() {
    let setup = Setup::opened();
    setup.enter("{\"a\":[1]}");
    setup.click("cf-view-tree");
    assert_eq!(setup.data(|d| d.get_result()), 2);
    assert_eq!(
        setup.host.settings.borrow().compare_format.output_view,
        OutputView::Tree
    );
    setup.click("cf-view-text");
    assert_eq!(setup.data(|d| d.get_result()), 1);
}
