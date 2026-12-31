//! Dragging rows of the tree, with the pointer and as positions.

use slint::platform::{PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};
use tt_http::store::RelPath;

use super::tree_tests::Made;
use crate::collections::Target;
use crate::collections::drag::{ROW, drop_at, reordered};
use crate::collections::tree::{self, Row};

fn made_with_folder() -> Made {
    let made = Made::new();
    made.setup.act("new-tab", 0);
    made.setup.edit("url", "http://a.test/two");
    made.setup.act("save", 0);
    made.setup.edit("form-name", "Two");
    made.setup.act("form-ok", 0);
    made.select("Shop");
    made.setup.act("tree-menu", 0);
    made.setup.act("menu-pick", 1);
    made.setup.edit("form-name", "Books");
    made.setup.act("form-ok", 0);
    made
}

fn row(made: &Made, name: &str) -> i32 {
    let at = made.names().iter().position(|n| n == name).expect("a row");
    i32::try_from(at).expect("small")
}

/// Drags `name` to `part` pixels below the top of the row of `onto`.
fn drag(made: &Made, name: &str, onto: &str, part: i32) {
    made.setup.act("drag-start", row(made, name));
    made.setup.act("drag-move", row(made, onto) * ROW + part);
    made.setup.act("drag-drop", 0);
}

#[test]
fn a_drag_reorders_and_moves_into_a_folder_like_the_menu() {
    let made = made_with_folder();
    // no `order` yet: by name
    assert_eq!(made.names(), ["Shop", "Books", "One", "Two"]);
    drag(&made, "Two", "One", 2);
    assert_eq!(made.names(), ["Shop", "Books", "Two", "One"]);
    drag(&made, "Two", "Books", ROW / 2);
    assert!(made.root().join("books/two.toml").is_file());
    drag(&made, "Books", "One", ROW - 2);
    assert!(
        row(&made, "One") < row(&made, "Books"),
        "{:?}",
        made.names()
    );
    // onto itself, above the list and below every row: nothing
    let before = made.names();
    drag(&made, "One", "One", 2);
    made.setup.act("drag-start", row(&made, "One"));
    made.setup.act("drag-move", 900);
    made.setup.act("drag-drop", 0);
    assert_eq!(made.names(), before);
}

#[test]
fn the_insertion_line_shows_and_esc_cancels() {
    let made = made_with_folder();
    made.setup.act("drag-start", row(&made, "Two"));
    made.setup.act("drag-move", ROW + 2);
    assert_eq!(made.setup.data(|d| d.get_drag_line()), 1);
    assert_eq!(made.setup.data(|d| d.get_drag_label()), "Two");
    made.setup.act("escape", 0);
    assert_eq!(made.setup.data(|d| d.get_drag_line()), -1);
    assert_eq!(made.setup.data(|d| d.get_drag_label()), "");
    made.setup.act("drag-move", ROW + 2);
    made.setup.act("drag-drop", 0);
    assert_eq!(made.names(), ["Shop", "Books", "One", "Two"]);
}

#[test]
fn the_pointer_drags_a_row_and_does_not_open_it() {
    let made = made_with_folder();
    // the menu that made the folder was not closed by a click
    made.setup.data(|d| d.set_menu_open(false));
    made.setup.turn();
    let found = i_slint_backend_testing::ElementQuery::from_root(&made.setup.ui())
        .match_predicate(|e| {
            e.accessible_label()
                .is_some_and(|l| l.starts_with("GET Two"))
        })
        .find_all();
    // the tab of the request has the same words; the row is in the sidebar
    let element = (found.iter())
        .find(|e| e.absolute_position().x < 200.0 && e.absolute_position().y > 60.0)
        .expect("the row");
    let at = element.absolute_position();
    let ui = made.setup.ui();
    let at_y = |dy: f32| LogicalPosition::new(at.x + 60.0, at.y + dy);
    let button = PointerEventButton::Left;
    let window = ui.window();
    window.dispatch_event(WindowEvent::PointerPressed {
        position: at_y(14.0),
        button,
    });
    for dy in [0.0, -14.0, -26.0] {
        window.dispatch_event(WindowEvent::PointerMoved { position: at_y(dy) });
        made.setup.settle();
    }
    assert_eq!(made.setup.data(|d| d.get_drag_line()), 2);
    window.dispatch_event(WindowEvent::PointerReleased {
        position: at_y(-26.0),
        button,
    });
    made.setup.settle();
    assert_eq!(made.names(), ["Shop", "Books", "Two", "One"]);
}

#[test]
fn positions_never_leave_the_collection_or_enter_themselves() {
    let rel = |p: &str| RelPath::parse(p).expect("path");
    let make = |target: Target, kind: i32, depth: i32| Row {
        target,
        kind,
        depth,
        name: String::new(),
        method: String::new(),
        expanded: true,
        warning: false,
    };
    let a = std::path::PathBuf::from("C:/a");
    let b = std::path::PathBuf::from("C:/b");
    let folder = Target::Folder(a.clone(), rel("f"));
    let rows = [
        make(Target::Collection(a.clone()), tree::COLLECTION, 0),
        make(folder.clone(), tree::FOLDER, 1),
        make(
            Target::Request(a.clone(), rel("f/x.toml")),
            tree::REQUEST,
            2,
        ),
        make(Target::Request(a.clone(), rel("y.toml")), tree::REQUEST, 1),
        make(Target::Collection(b.clone()), tree::COLLECTION, 0),
    ];
    assert_eq!(drop_at(&rows, &folder, ROW + 14), None, "into itself");
    assert_eq!(drop_at(&rows, &folder, 2 * ROW + 2), None, "into itself");
    assert_eq!(drop_at(&rows, &folder, 4 * ROW + 14), None, "another one");
    assert_eq!(drop_at(&rows, &folder, -1), None);
    let into = drop_at(&rows, &Target::Request(a, rel("y.toml")), ROW + 14).expect("into f");
    assert_eq!((into.parent, into.into), (rel("f"), Some(1)));
    let names: Vec<String> = ["a", "b", "c"].map(str::to_owned).into();
    assert_eq!(
        reordered(&names, "c", Some("a")).expect("moved"),
        ["c", "a", "b"]
    );
    assert_eq!(
        reordered(&names, "a", None).expect("moved"),
        ["b", "c", "a"]
    );
    assert_eq!(reordered(&names, "a", Some("b")), None, "where it is");
}
