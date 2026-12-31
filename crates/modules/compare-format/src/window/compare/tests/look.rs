//! What the block, the gutter and the change map are given.

use slint::platform::Key;
use slint::{ComponentHandle, Model};

use super::*;
use crate::ui::ViewRow;

fn block(setup: &Setup) -> [String; 4] {
    data(setup, |d| {
        [
            d.get_count(),
            d.get_count_word(),
            d.get_added(),
            d.get_removed(),
        ]
        .map(|s| s.to_string())
    })
}

fn view_rows(setup: &Setup) -> Vec<ViewRow> {
    data(setup, |d| d.get_diff_view().rows.iter().collect())
}

/// `(left, right)` of the gutter, per visual row.
fn links(setup: &Setup) -> Vec<(i32, i32)> {
    view_rows(setup)
        .iter()
        .map(|r| (r.link_left, r.link_right))
        .collect()
}

/// The place in the changes that the block names, and the current mark of the map.
fn at(setup: &Setup) -> (String, usize) {
    let marks: Vec<_> = data(setup, |d| d.get_diff_view().marks.iter().collect());
    let current = marks.iter().filter(|m| m.current).count();
    assert_eq!(current, 1, "one current mark");
    (change(setup), marks.len())
}

#[test]
fn the_block_counts_changes_and_lines() {
    let setup = compared("a\nb\nc\n", "a\nB\nc\nd\ne\n");
    assert_eq!(block(&setup), ["2", "changes", "+3 added", "−1 removed"]);
    assert_eq!(status(&setup), "2 changes · +3 −1");
    let setup = compared("a", "b");
    assert_eq!(block(&setup), ["1", "change", "+1 added", "−1 removed"]);
    let setup = compared("a", "a");
    assert_eq!(block(&setup), ["", "", "", ""]);
    assert_eq!(status(&setup), "The two sides are identical.");
}

#[test]
fn the_position_follows_the_arrows_and_the_map() {
    let left = numbered(400, &[]);
    let right = numbered(400, &[(5, "one"), (200, "two"), (390, "three")]);
    let setup = compared(&left, &right);
    assert_eq!(at(&setup), ("Change 1 of 3".into(), 3));
    let serial = |s: &Setup| data(s, |d| d.get_diff_view().flash_serial);
    let framed = serial(&setup);
    setup.click("cf-next-change");
    assert_eq!(at(&setup).0, "Change 2 of 3");
    assert!(serial(&setup) > framed, "a jump frames the change");
    setup.click("cf-prev-change");
    setup.click("cf-prev-change");
    assert_eq!(at(&setup).0, "Change 3 of 3", "it wraps");
    act(&setup, |d| d.invoke_map_clicked(0.0));
    assert_eq!(at(&setup).0, "Change 1 of 3");
    act(&setup, |d| d.invoke_map_clicked(1.0));
    assert_eq!(at(&setup).0, "Change 3 of 3");
}

#[test]
fn replaced_lines_have_both_halves() {
    let setup = compared("a\nx\nb", "a\ny\nb");
    assert_eq!(links(&setup), [(0, 0), (1, 2), (0, 0)]);
}

#[test]
fn a_pure_addition_starts_with_a_line_across_the_left_side() {
    let setup = compared("a\nb\n", "a\n1\n2\nb\n");
    assert_eq!(links(&setup), [(0, 0), (4, 2), (0, 2), (0, 0)]);
}

#[test]
fn a_pure_removal_starts_with_a_line_across_the_right_side() {
    let setup = compared("a\n1\n2\nb\n", "a\nb\n");
    assert_eq!(links(&setup), [(0, 0), (1, 3), (1, 0), (0, 0)]);
}

#[test]
fn surplus_lines_of_a_replaced_block_have_one_half_and_no_line() {
    let setup = compared("a\nx\nb", "a\ny\nz\nb");
    assert_eq!(links(&setup), [(0, 0), (1, 2), (0, 2), (0, 0)]);
}

#[test]
fn a_wrapped_line_keeps_the_half_of_the_side_that_still_has_text() {
    let long = "word ".repeat(80);
    let setup = compared(&format!("{long}\n"), "short\n");
    let all = links(&setup);
    assert!(all.len() > 1, "the left line wraps");
    assert_eq!(all[0], (1, 2));
    assert!(all[1..].iter().all(|&l| l == (1, 0)), "{all:?}");
}

#[test]
fn unified_rows_have_no_gutter() {
    let setup = compared("a\nx\nb", "a\ny\nb");
    act(&setup, |d| d.invoke_view_requested(1));
    assert!(links(&setup).iter().all(|&l| l == (0, 0)));
}

#[test]
fn the_block_takes_a_second_row_in_a_narrow_window() {
    let setup = compared("a\nb\nc\n", "a\nB\nc\nd\n");
    let top = |setup: &Setup, id: &str| setup.element(id).absolute_position().y;
    let resize = |width: f32, height: f32| {
        setup
            .ui()
            .window()
            .set_size(slint::LogicalSize::new(width, height));
        setup.settle();
    };
    resize(1000.0, 680.0);
    let wide = top(&setup, "cf-options") - top(&setup, "cf-status");
    assert!(wide.abs() < 30.0, "one row: {wide}");
    resize(720.0, 480.0);
    let narrow = top(&setup, "cf-options") - top(&setup, "cf-status");
    assert!(narrow > 30.0, "two rows: {narrow}");
    let button = setup.element("cf-compare");
    assert!(button.absolute_position().x + button.size().width <= 720.0 - 12.0);
}

#[test]
fn typed_text_survives_every_tab_stage_view_and_menu() {
    let setup = opened();
    type_side(&setup, "cf-left", "left text");
    type_side(&setup, "cf-right", "right text");
    setup.click("cf-compare");
    act(&setup, |d| d.invoke_view_requested(1));
    setup.click("cf-options");
    setup.click("menu-ignore-case");
    setup.key(&[], Key::Escape);
    setup.click("cf-tab-format");
    setup.enter("[1]");
    setup.click("cf-view-tree");
    setup.click("cf-tab-compare");
    setup.click("cf-stage-inputs");
    let value = |id: &str| setup.element(id).accessible_value().map(|v| v.to_string());
    assert_eq!(value("cf-left").as_deref(), Some("left text"));
    assert_eq!(value("cf-right").as_deref(), Some("right text"));
    setup.click("cf-tab-format");
    assert_eq!(value("cf-input").as_deref(), Some("[1]"));
}
