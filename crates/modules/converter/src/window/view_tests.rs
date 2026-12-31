//! Keyboard moves in the lists of both tabs, tooltips shown on focus, and the least window size.

use slint::platform::Key;
use slint::{ComponentHandle, LogicalSize};

use crate::module::tests::{Setup, settle};
use crate::ui::FocusTip;

fn setup() -> Setup {
    Setup::opened(|_, _| {})
}

fn tip(setup: &Setup) -> String {
    setup.ui().global::<FocusTip<'_>>().get_text().into()
}

fn selected(setup: &Setup, id: &str) -> bool {
    setup.element(id).accessible_item_selected() == Some(true)
}

/// From the input: the From select, Swap, the result, the To select, both Copy buttons.
fn tab_to_tiles(setup: &Setup) {
    for _ in 0..7 {
        setup.press(Key::Tab);
    }
}

#[test]
fn the_tiles_are_one_tab_stop_that_moves_by_one_and_by_a_row() {
    let setup = setup();
    setup.type_into("unit-query", "1 km");
    tab_to_tiles(&setup);
    // mm cm / m in / ft yd / mi
    assert!(selected(&setup, "common-mm"));
    setup.press(Key::RightArrow);
    assert!(selected(&setup, "common-cm"));
    setup.press(Key::DownArrow);
    assert!(selected(&setup, "common-in"));
    setup.press(Key::LeftArrow);
    assert!(selected(&setup, "common-m"));
    setup.press(Key::UpArrow);
    assert!(selected(&setup, "common-mm"));
    setup.press(Key::UpArrow);
    assert!(selected(&setup, "common-mm"), "stops at the edge");
    setup.press(Key::DownArrow);
    setup.press(Key::Return);
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("1000"));
    // one Tab stop: the next Tab leaves the tiles
    setup.press(Key::Tab);
    setup.press(Key::Return);
    assert_eq!(setup.desktop.copies.borrow().len(), 1);
}

#[test]
fn the_rail_is_one_tab_stop_and_arrows_change_the_category() {
    let setup = setup();
    setup.press_with(&[Key::Shift], Key::Backtab);
    setup.press(Key::DownArrow);
    assert!(selected(&setup, "category-1"));
    assert_eq!(setup.units(|u| u.get_query()), "1");
    setup.press(Key::DownArrow);
    assert!(selected(&setup, "category-2"));
    setup.press(Key::UpArrow);
    assert!(selected(&setup, "category-1"));
    setup.press(Key::End);
    assert!(selected(&setup, "category-13"));
    setup.press(Key::Home);
    assert!(selected(&setup, "category-0"));
    setup.press(Key::Tab);
    setup.press("7");
    assert_eq!(
        setup.units(|u| u.get_query()),
        "7",
        "next is the input, selected"
    );
}

#[test]
fn keyboard_focus_shows_the_tooltips() {
    let setup = setup();
    setup.type_into("unit-query", "1 km");
    setup.press(Key::Tab);
    setup.press(Key::Tab);
    assert_eq!(tip(&setup), "Swap units (Ctrl+Shift+S)");
    let swap = setup.element("unit-swap");
    let described = swap.accessible_description();
    assert_eq!(described.as_deref(), Some("Swap units (Ctrl+Shift+S)"));
    for _ in 0..3 {
        setup.press(Key::Tab);
    }
    assert_eq!(tip(&setup), "Enter");
    setup.press(Key::Tab);
    assert_eq!(tip(&setup), "Shift+Enter");
    for (id, text) in [("tab-units", "Ctrl+1"), ("tab-time", "Ctrl+2")] {
        let tab = setup.element(id);
        assert_eq!(tab.accessible_description().as_deref(), Some(text));
    }
}

#[test]
fn the_least_window_shows_an_icon_rail_that_names_itself() {
    let setup = setup();
    setup.frame();
    let ui = setup.ui();
    ui.window().set_size(LogicalSize::new(640.0, 440.0));
    settle();
    setup.type_into("unit-query", "5 ft 3 in");
    let mut bottom = 0.0;
    for at in 0..14 {
        let item = setup.element(&format!("category-{at}"));
        assert!(item.size().width <= 44.0);
        assert!(item.accessible_description().is_some_and(|d| !d.is_empty()));
        bottom = item.absolute_position().y + item.size().height;
    }
    assert!(bottom <= 440.0, "all categories fit: {bottom}");
    for id in ["unit-query", "value-to", "unit-to", "copy-with-unit"] {
        let element = setup.element(id);
        let right = element.absolute_position().x + element.size().width;
        assert!(right <= 640.0 - 12.0, "{id} ends at {right}");
    }
    setup.press_with(&[Key::Shift], Key::Backtab);
    assert_eq!(tip(&setup), "Length");
    setup.press(Key::DownArrow);
    assert_eq!(tip(&setup), "Mass");
}

#[test]
fn up_and_down_run_through_people_then_machines() {
    let setup = Setup::opened(|_, desktop| {
        *desktop.zone.borrow_mut() = crate::zone("UTC").expect("a zone");
    });
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "1798761600");
    // Now, the unit of the number, the results
    for _ in 0..3 {
        setup.press(Key::Tab);
    }
    let order = [
        "local",
        "utc",
        "rfc-2822",
        "relative",
        "weekday",
        "iso-week",
        "day-of-year",
        "iso-8601",
        "iso-8601-utc",
        "unix-seconds",
        "unix-milliseconds",
        "unix-microseconds",
        "unix-nanoseconds",
    ];
    for (at, slug) in order.iter().enumerate() {
        let id = format!("time-out-{slug}");
        assert!(selected(&setup, &id), "{at}: {slug}");
        setup.press(Key::DownArrow);
    }
    setup.press(Key::Return);
    let last = setup.desktop.last_copy();
    assert_eq!(last.as_deref(), Some("1798761600000000000"));
    let x = |slug: &str| {
        setup
            .element(&format!("time-out-{slug}"))
            .absolute_position()
            .x
    };
    // the last rows of each group, in view at both sizes
    assert!(x("iso-8601") > x("day-of-year"), "two columns");
    setup.ui().window().set_size(LogicalSize::new(640.0, 440.0));
    settle();
    // a move scrolls the stacked list to where both rows are in view
    setup.press(Key::UpArrow);
    assert_eq!(x("iso-8601"), x("day-of-year"), "stacked when narrow");
}

#[test]
fn the_answer_says_the_moment_in_words() {
    let setup = Setup::opened(|_, desktop| {
        *desktop.zone.borrow_mut() = crate::zone("Asia/Ho_Chi_Minh").expect("a zone");
    });
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "1798761600");
    let (day, clock) = setup.time(|t| (t.get_day(), t.get_clock()));
    assert_eq!(day, "Friday, 1 January 2027");
    assert_eq!(clock, "07:00:00");
    let line = setup.element("time-readas").accessible_label();
    assert_eq!(
        line.as_deref(),
        Some("Local time, Asia/Ho_Chi_Minh, UTC+07:00 · Read as: Unix seconds")
    );
    setup.click("time-mode-duration");
    setup.type_into("duration-input", "90m");
    assert_eq!(setup.time(|t| t.get_words()), "1 h 30 min");
    assert_eq!(setup.time(|t| t.get_day()), "");
}
