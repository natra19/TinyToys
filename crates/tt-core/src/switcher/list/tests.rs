use std::path::PathBuf;

use super::*;
use crate::switcher::{RawWindow, Snapshot};

/// Windows as `(id, app, title)` in stacking order; the first is in the foreground.
pub(crate) fn list_of(windows: &[(isize, &str, &str)]) -> WindowList {
    let windows: Vec<RawWindow> = windows
        .iter()
        .map(|&(id, app, title)| RawWindow {
            window: id,
            title: title.into(),
            exe: Some(PathBuf::from(format!("{app}.exe"))),
            visible: true,
            ..RawWindow::default()
        })
        .collect();
    let foreground = windows.first().map_or(0, |w| w.window);
    WindowList::build(
        &Snapshot {
            windows,
            foreground,
        },
        &[],
    )
}

fn sample() -> WindowList {
    list_of(&[
        (1, "a", "one - a"),
        (2, "b", "Ghi chú"),
        (3, "a", "three"),
        (4, "c", "four"),
        (5, "a", "Đường"),
    ])
}

#[test]
fn columns_follow_their_first_window_and_the_flat_list_runs_by_column() {
    let list = sample();
    let names: Vec<&str> = list.apps.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["a", "b", "c"]);
    assert_eq!(list.view("").flat(), [1, 3, 5, 2, 4]);
    assert_eq!(list.apps[0].windows[0].label, "one");
    assert_eq!(list.apps[0].windows[0].title, "one - a");
    // Stacking order, not the flat list.
    assert_eq!(list.previous(), Some(2));
}

#[test]
fn previous_with_none_one_or_an_unlisted_foreground() {
    assert_eq!(list_of(&[]).previous(), None);
    assert_eq!(list_of(&[(1, "a", "x")]).previous(), Some(1));
    let windows = [1, 2].map(|id| RawWindow {
        window: id,
        title: "t".into(),
        visible: true,
        ..RawWindow::default()
    });
    let snapshot = Snapshot {
        windows: windows.to_vec(),
        foreground: 99,
    };
    assert_eq!(WindowList::build(&snapshot, &[]).previous(), Some(1));
}

#[test]
fn filtering_ignores_case_and_diacritics_and_matches_the_app_name() {
    let list = sample();
    assert_eq!(list.view("ghi chu").flat(), [2]);
    assert_eq!(list.view("DUONG").flat(), [5]);
    assert_eq!(list.view("a").flat(), [1, 3, 5]);
    assert_eq!(list.view("- a").flat(), [1]);
    assert!(list.view("zzz").columns.is_empty());
}

#[test]
fn moves_in_the_view() {
    let view = sample().view("");
    assert_eq!(view.step(4, false), Some(1));
    assert_eq!(view.step(1, true), Some(4));
    assert_eq!(view.row_step(1, true), Some(5));
    assert_eq!(view.row_step(5, false), Some(1));
    assert_eq!(view.column_step(5, false), Some(2));
    assert_eq!(view.column_step(2, true), Some(1));
    assert_eq!(view.column_step(1, true), Some(1));
    assert_eq!(view.column_step(4, false), Some(4));
    assert_eq!(view.digit(4), Some(2));
    assert_eq!(view.digit(0), None);
    assert_eq!(view.digit(6), None);
}

#[test]
fn removing_drops_empty_columns() {
    let mut list = sample();
    list.remove(2);
    assert_eq!(list.len(), 4);
    assert_eq!(list.apps.len(), 2);
    list.remove(1);
    assert_eq!(list.previous(), Some(3));
}
