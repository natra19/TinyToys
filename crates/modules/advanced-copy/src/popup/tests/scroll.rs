//! Where the History list is scrolled to.

use super::*;

/// Room for the pixel rounding of the layout.
const NEAR: f32 = 1.0;
/// Left free below the last row.
const MARGIN: f32 = 4.0;

fn list(popup: &Popup) -> ElementHandle {
    ElementQuery::from_root(popup.shared.component())
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|l| l == "Clipboard history")
        })
        .find_first()
        .expect("list")
}

/// How far the row's top is below the top of the list.
fn top(popup: &Popup, id: &str) -> f32 {
    find(popup, id).expect("row").absolute_position().y - list(popup).absolute_position().y
}

/// How far the row's bottom is above the bottom of the list.
fn gap(popup: &Popup, id: &str) -> f32 {
    let row = find(popup, id).expect("row");
    list(popup).size().height - top(popup, id) - row.size().height
}

fn item_row(n: usize) -> String {
    format!("popup-history-{n}")
}

fn opened() -> (Popup, Events) {
    let many = (0..25).map(|n| item(&n.to_string(), "text")).collect();
    in_history(HistoryState::Items(many))
}

fn down(popup: &Popup, times: usize) {
    for _ in 0..times {
        press(popup, Key::DownArrow);
    }
}

/// Rows that are wholly visible before anything scrolls.
fn page(popup: &Popup) -> usize {
    (0..25)
        .take_while(|&n| gap(popup, &item_row(n)) >= 0.0)
        .count()
}

/// Expands the selected item, named `id`, to `formats`.
fn expand(popup: &Popup, id: &str, formats: &[Format]) {
    press(popup, Key::RightArrow);
    popup.set_item_formats(id, formats.to_vec());
    settle();
}

#[test]
fn moving_inside_the_page_does_not_scroll() {
    let (popup, _) = opened();
    assert!(page(&popup) > 3);
    down(&popup, 1);
    assert!(top(&popup, &item_row(0)).abs() <= NEAR);
    down(&popup, 2);
    press(&popup, Key::UpArrow);
    assert!(top(&popup, &item_row(0)).abs() <= NEAR);
}

#[test]
fn a_row_below_the_page_comes_to_the_bottom_edge() {
    let (popup, _) = opened();
    let next = page(&popup);
    down(&popup, next);
    assert!((gap(&popup, &item_row(next)) - MARGIN).abs() <= NEAR);
}

#[test]
fn expanding_an_item_whose_formats_fit_does_not_move_it() {
    let (popup, _) = opened();
    down(&popup, 1);
    let before = top(&popup, &item_row(1));
    expand(&popup, "1", &[Format::PlainText, Format::Json]);
    assert!((top(&popup, &item_row(1)) - before).abs() <= NEAR);
}

#[test]
fn expanding_at_the_bottom_scrolls_as_little_as_needed() {
    let (popup, _) = opened();
    let next = page(&popup);
    down(&popup, next);
    expand(
        &popup,
        &next.to_string(),
        &[Format::PlainText, Format::Json],
    );
    assert!((gap(&popup, "popup-format-json") - MARGIN).abs() <= NEAR);
}

#[test]
fn a_block_taller_than_the_list_shows_its_item_at_the_top() {
    let (popup, _) = opened();
    down(&popup, 6);
    expand(&popup, "6", &Format::ALL);
    assert!(top(&popup, &item_row(6)).abs() <= NEAR);
}

/// The last row ends the list, with no more than the margin left empty below it.
fn ends_the_list(popup: &Popup, last: usize) -> bool {
    (-NEAR..=MARGIN + NEAR).contains(&gap(popup, &item_row(last)))
}

/// Selects the last item and goes up `up` rows, still scrolled to the end.
fn at_the_end(popup: &Popup, up: usize) {
    press(popup, Key::UpArrow);
    for _ in 0..up {
        press(popup, Key::UpArrow);
    }
    assert!(ends_the_list(popup, 24));
}

#[test]
fn a_removed_item_leaves_no_empty_space_at_the_end() {
    let (popup, _) = opened();
    at_the_end(&popup, 2);
    popup.item_removed("24");
    settle();
    // the notice line takes room too: the end may now be below the list, never above its edge
    assert!(gap(&popup, &item_row(23)) <= MARGIN + NEAR);
    assert!(gap(&popup, &item_row(22)) >= -NEAR);
}

#[test]
fn collapsing_at_the_end_leaves_no_empty_space() {
    let (popup, _) = opened();
    press(&popup, Key::UpArrow);
    expand(&popup, "24", &[Format::PlainText, Format::Json]);
    press(&popup, Key::LeftArrow);
    assert!(ends_the_list(&popup, 24));
}
