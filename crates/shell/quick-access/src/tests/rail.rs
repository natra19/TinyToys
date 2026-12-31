//! The rail at rest and open: by the pointer, by the keyboard and by the filter.

use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use super::fake::Setup;
use super::fixtures::SMALL;

fn open() -> Setup {
    let setup = Setup::open(Some(SMALL));
    setup.settle();
    setup
}

fn send(setup: &Setup, event: WindowEvent) {
    setup.ui().window().dispatch_event(event);
}

/// Lets time pass in small steps, so that a timer and then the motion it starts both run.
fn pass(millis: u64) {
    for _ in 0..millis / 10 {
        mock_elapsed_time(Duration::from_millis(10));
    }
}

fn width(setup: &Setup) -> f32 {
    setup.element("qa-rail-new-note").size().width
}

/// The right edge of an entry, which is where its icon is.
fn right_edge(setup: &Setup) -> f32 {
    let entry = setup.element("qa-rail-new-note");
    entry.absolute_position().x + entry.size().width
}

fn centre(setup: &Setup, id: &str) -> LogicalPosition {
    let element = setup.element(id);
    let at = element.absolute_position();
    let size = element.size();
    LogicalPosition::new(at.x + size.width - 18.0, at.y + size.height / 2.0)
}

fn board(setup: &Setup) -> Vec<(f32, f32)> {
    ["qa-group-0", "qa-group-1"]
        .iter()
        .map(|id| {
            let at = setup.element(id).absolute_position();
            (at.x, at.y)
        })
        .collect()
}

#[test]
fn the_pointer_opens_it_after_a_pause_and_the_board_stays_where_it_is() {
    let setup = open();
    let (rest, edge, apps) = (width(&setup), right_edge(&setup), board(&setup));
    assert!((32.0..52.0).contains(&rest), "{rest}");

    let position = centre(&setup, "qa-rail-new-note");
    send(&setup, WindowEvent::PointerMoved { position });
    pass(60);
    assert_eq!(width(&setup), rest, "opened without a pause");
    pass(400);
    assert!(width(&setup) > 140.0, "{}", width(&setup));
    assert_eq!(right_edge(&setup), edge);
    assert_eq!(board(&setup), apps);

    let position = LogicalPosition::new(100.0, 200.0);
    send(&setup, WindowEvent::PointerMoved { position });
    pass(100);
    assert!(width(&setup) > 140.0, "closed without lingering");
    pass(500);
    assert_eq!(width(&setup), rest);
}

#[test]
fn a_click_works_while_it_is_at_rest() {
    let setup = open();
    let position = centre(&setup, "qa-rail-new-note");
    let button = PointerEventButton::Left;
    send(&setup, WindowEvent::PointerMoved { position });
    send(&setup, WindowEvent::PointerPressed { position, button });
    send(&setup, WindowEvent::PointerReleased { position, button });
    setup.settle();
    assert_eq!(setup.lines(), ["restore", "run new-note"]);
}

#[test]
fn the_selection_opens_it_and_leaving_closes_it() {
    let setup = open();
    let rest = width(&setup);
    setup.key(Key::DownArrow);
    for _ in 0..4 {
        setup.key(Key::RightArrow);
    }
    pass(400);
    assert!(width(&setup) > 140.0, "{}", width(&setup));
    setup.key(Key::LeftArrow);
    pass(400);
    assert_eq!(width(&setup), rest);
}
