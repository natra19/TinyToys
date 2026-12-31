// a list of one change is one range
#![allow(clippy::single_range_in_vec_init)]

use std::ops::Range;

use super::*;

fn ys(marks: &[Mark]) -> Vec<(f32, f32, bool)> {
    marks.iter().map(|m| (m.y, m.h, m.current)).collect()
}

#[test]
fn a_change_is_at_its_share_of_the_strip() {
    let spans = [10..20, 50..51];
    assert_eq!(
        ys(&marks(&spans, 100, 200.0, None)),
        [(20.0, 20.0, false), (100.0, 4.0, false)]
    );
}

#[test]
fn the_current_change_is_alone_and_on_top() {
    let spans = [10..20, 50..51];
    assert_eq!(
        ys(&marks(&spans, 100, 200.0, Some(0))),
        [(100.0, 4.0, false), (20.0, 20.0, true)]
    );
}

#[test]
fn many_changes_merge_into_at_most_one_per_pixel_row() {
    let spans: Vec<Range<usize>> = (0..100_000).map(|i| i * 4..i * 4 + 1).collect();
    let all = marks(&spans, 400_000, 500.0, None);
    assert!(all.len() <= 500, "{}", all.len());
    assert!(all.windows(2).all(|w| w[1].y >= w[0].y + w[0].h));
    let last = all.last().expect("marks");
    assert!(last.y + last.h <= 500.0);
}

#[test]
fn the_last_change_stays_on_the_strip() {
    let spans = [99..100];
    assert_eq!(ys(&marks(&spans, 100, 100.0, None)), [(96.0, 4.0, false)]);
}

#[test]
fn nothing_without_rows_or_height() {
    assert!(marks(&[], 100, 200.0, None).is_empty());
    assert!(marks(&[0..1], 0, 200.0, None).is_empty());
    assert!(marks(&[0..1], 10, 0.0, None).is_empty());
}

#[test]
fn a_click_goes_to_the_nearest_change() {
    let spans = [10..20, 50..51, 90..95];
    for (at, want) in [
        (0, 0),
        (12, 0),
        (19, 0),
        (34, 0),
        (36, 1),
        (50, 1),
        (80, 2),
        (500, 2),
    ] {
        assert_eq!(nearest(&spans, at), Some(want), "row {at}");
    }
    assert_eq!(nearest(&[], 3), None);
}
