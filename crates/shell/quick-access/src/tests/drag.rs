//! Dragging tiles and members with the pointer.

use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use super::fake::Setup;
use super::fixtures::{LOOSE, SMALL};

/// The middle of a tile, or a point near its left edge.
fn point(setup: &Setup, id: &str, along: f32) -> LogicalPosition {
    let element = setup.element(id);
    let (at, size) = (element.absolute_position(), element.size());
    LogicalPosition::new(at.x + size.width * along, at.y + size.height / 2.0)
}

fn middle(setup: &Setup, id: &str) -> LogicalPosition {
    point(setup, id, 0.5)
}

fn send(setup: &Setup, event: WindowEvent) {
    setup.ui().window().dispatch_event(event);
    setup.settle();
}

/// Presses on `from` and moves to `to` without letting go.
fn hold(setup: &Setup, from: LogicalPosition, to: LogicalPosition) {
    send(setup, WindowEvent::PointerMoved { position: from });
    send(
        setup,
        WindowEvent::PointerPressed {
            position: from,
            button: PointerEventButton::Left,
        },
    );
    for step in 1..=8 {
        let part = step as f32 / 8.0;
        let position = LogicalPosition::new(
            from.x + (to.x - from.x) * part,
            from.y + (to.y - from.y) * part,
        );
        send(setup, WindowEvent::PointerMoved { position });
    }
}

fn release(setup: &Setup, position: LogicalPosition) {
    send(
        setup,
        WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        },
    );
}

fn drag(setup: &Setup, from: LogicalPosition, to: LogicalPosition) {
    hold(setup, from, to);
    release(setup, to);
}

#[test]
fn dropping_a_pin_on_another_makes_a_folder_at_once_and_asks_its_name() {
    let setup = Setup::open(Some(LOOSE));
    let (from, to) = (middle(&setup, "qa-item-0-1"), middle(&setup, "qa-item-0-2"));
    hold(&setup, from, to);
    assert_eq!(
        setup.label("qa-drag-status"),
        "Release to group with Contoso Mail"
    );
    assert_eq!(
        setup.file().as_deref(),
        Some(LOOSE),
        "not written while held"
    );
    release(&setup, to);
    assert!(setup.find("qa-rename").is_some());
    assert_eq!(setup.shown().len(), 4);
    // typing replaces the suggested name
    setup.type_text("Office");
    setup.key(Key::Return);
    assert!(setup.find("qa-rename").is_none());
    let file = setup.file().expect("a file");
    assert!(file.contains("name = \"Office\""), "{file}");
    // the folder stands where the target was, the target first
    assert_eq!(setup.shown()[1], "Office, group, 2 apps");
    let at = |what: &str| file.find(what).unwrap_or_else(|| panic!("no {what}"));
    assert!(at("Contoso.Mail") < at("awake-toggle"));
    // the name belongs to the step that made the folder
    setup.ctrl("z");
    assert_eq!(setup.shown().len(), 5);
}

#[test]
fn dropping_on_a_folder_adds_at_its_end() {
    let layout = format!(
        "{LOOSE}[[group]]\nname = \"Work\"\nat = 0\n\
         [[group.item]]\ntype = \"app\"\napp_id = \"Contoso.One\"\n\
         [[group.item]]\ntype = \"app\"\napp_id = \"Contoso.Two\"\n"
    );
    let setup = Setup::open(Some(&layout));
    let (from, to) = (middle(&setup, "qa-item-0-2"), middle(&setup, "qa-group-1"));
    drag(&setup, from, to);
    assert_eq!(setup.shown()[0], "Work, group, 3 apps");
    assert!(setup.find("qa-rename").is_none());
}

#[test]
fn an_edge_reorders_and_is_one_undo_step() {
    let setup = Setup::open(Some(LOOSE));
    let (from, to) = (
        middle(&setup, "qa-item-0-2"),
        point(&setup, "qa-item-0-0", 0.05),
    );
    drag(&setup, from, to);
    assert_eq!(setup.shown()[0], "Contoso Mail, Pinned");
    assert_eq!(setup.shown().len(), 5);
    setup.ctrl("z");
    assert_eq!(setup.shown()[0], "Pick a color, Pinned");
}

#[test]
fn escape_cancels_a_drag() {
    let setup = Setup::open(Some(LOOSE));
    let (from, to) = (middle(&setup, "qa-item-0-0"), middle(&setup, "qa-item-0-2"));
    hold(&setup, from, to);
    setup.key(Key::Escape);
    release(&setup, to);
    assert_eq!(setup.file().as_deref(), Some(LOOSE));
    assert!(setup.popup.is_open() && setup.launched().is_empty());
}

#[test]
fn a_member_dragged_over_the_edge_of_its_folder_leaves_it() {
    let setup = Setup::open(Some(SMALL));
    setup.click("qa-group-1");
    let from = middle(&setup, "qa-item-1-2");
    let element = setup.element("qa-folder");
    let below = element.absolute_position().y + element.size().height + 30.0;
    let out = LogicalPosition::new(from.x, below);
    let to = point(&setup, "qa-group-0", 0.05);
    hold(&setup, from, out);
    assert!(!setup.qa(|qa| qa.get_folder().shown), "the panel closes");
    send(&setup, WindowEvent::PointerMoved { position: to });
    release(&setup, to);
    let file = setup.file().expect("a file");
    assert!(file.contains("name = \"Pinned\""), "{file}");
    assert!(setup.shown().contains(&"Reports, Pinned".to_owned()));
}

#[test]
fn the_ghost_stays_in_the_popup_beside_the_pointer_and_off_the_status_chip() {
    let (width, height) = (824.0, 600.0);
    // first row, last column, last row and the last corner; then the views row itself
    for (x, y) in [
        (60.0, 140.0),
        (740.0, 300.0),
        (300.0, 590.0),
        (760.0, 590.0),
        (650.0, 100.0),
    ] {
        let (left, top) = crate::view::ghost_place(x, y, width, height);
        assert!(
            left >= 0.0 && left + 42.0 <= width && top + 42.0 <= height,
            "{x} {y}"
        );
        // the chip lies in the views row, above this
        assert!(top >= 118.0, "{x} {y}");
        assert!(left > x || left + 42.0 < x, "beside the pointer at {x} {y}");
    }
}
