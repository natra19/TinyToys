//! The dropdown, Esc and Tab, and the pointer.

use std::time::Duration;

use i_slint_backend_testing::{AccessibleLiveness, ElementHandle, mock_elapsed_time};
use slint::platform::{Key, PointerEventButton, WindowEvent};
use slint::{ComponentHandle, LogicalPosition};

use super::{HANOI, LONDON, NEW_YORK, label, moment, names, opened, read, saved, selected, three};
use crate::module::tests::{Setup, settle};

fn pointer(setup: &Setup, event: WindowEvent) {
    setup.ui().window().dispatch_event(event);
    settle();
}

fn press_at(setup: &Setup, position: LogicalPosition) {
    pointer(setup, WindowEvent::PointerMoved { position });
    let button = PointerEventButton::Left;
    pointer(setup, WindowEvent::PointerPressed { position, button });
}

fn release(setup: &Setup, position: LogicalPosition) {
    let button = PointerEventButton::Left;
    pointer(setup, WindowEvent::PointerReleased { position, button });
}

/// The middle of an hour cell of a row.
fn cell(setup: &Setup, row: usize, column: i32) -> LogicalPosition {
    let element = setup.element(&format!("place-{row}"));
    let (at, size) = (element.absolute_position(), element.size());
    let label = if size.width + 32.0 < 700.0 {
        186.0
    } else {
        204.0
    };
    let columns = read(setup, |d| d.get_columns()) as f32;
    let width = (size.width - label - 8.0) / columns;
    let top = ((size.height - 32.0) / 2.0).min(size.height - 60.0);
    LogicalPosition::new(
        at.x + label + (column as f32 + 0.5) * width,
        at.y + top + 16.0,
    )
}

#[test]
fn the_row_buttons_act_on_their_row_and_select_it() {
    let setup = three();
    assert!(setup.find("place-2-remove").is_none(), "not selected");
    assert_eq!(
        setup.element("place-0-remove").accessible_enabled(),
        Some(false)
    );
    assert_eq!(
        setup.element("place-0-up").accessible_enabled(),
        Some(false)
    );
    setup.press(Key::DownArrow);
    assert_eq!(label(&setup, "place-1-remove"), "Remove London");
    setup.click("place-1-down");
    assert_eq!(names(&setup), ["Hanoi", "New York City", "London"]);
    assert_eq!(selected(&setup), 2);
    setup.click("place-2-up");
    setup.click("place-1-home");
    assert_eq!(setup.settings().converter.home, 1);
    // the pointer over a row brings its buttons, and a click reaches them
    let at = setup.element("place-2").absolute_position();
    pointer(
        &setup,
        WindowEvent::PointerMoved {
            position: LogicalPosition::new(at.x + 300.0, at.y + 10.0),
        },
    );
    let remove = setup.element("place-2-remove");
    let (at, size) = (remove.absolute_position(), remove.size());
    let middle = LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    press_at(&setup, middle);
    release(&setup, middle);
    assert_eq!(names(&setup), ["Hanoi", "London"]);
}

#[test]
fn the_dropdown_adds_a_place_once_and_returns_to_the_button() {
    let setup = three();
    setup.click("place-add");
    assert!(read(&setup, |d| d.get_dropdown_open()));
    assert_eq!(
        label(&setup, "place-result-0"),
        "London, United Kingdom, UTC+00:00, 07:00, added"
    );
    setup.type_into("place-filter", "tokyo");
    setup.press(Key::Return);
    assert!(!read(&setup, |d| d.get_dropdown_open()));
    assert_eq!(names(&setup).last().map(String::as_str), Some("Tokyo"));
    assert_eq!(saved(&setup), names(&setup));
    assert_eq!(selected(&setup), 3);
    // the keyboard is on the button: typing opens it with what was typed
    setup.press("l");
    assert_eq!(read(&setup, |d| d.get_query()), "l");
    setup.type_into("place-filter", "london");
    setup.press(Key::Return);
    assert_eq!(names(&setup).len(), 4, "listed once");
    assert_eq!(selected(&setup), 1);
    // Enter, Space and Down open it too
    for key in [Key::Return, Key::Space, Key::DownArrow] {
        setup.press(key);
        assert!(read(&setup, |d| d.get_dropdown_open()));
        setup.press(Key::Escape);
        assert!(!read(&setup, |d| d.get_dropdown_open()));
    }
}

#[test]
fn a_thirteenth_place_is_refused() {
    let zones = [
        HANOI,
        LONDON,
        NEW_YORK,
        ("Dubai", "Asia/Dubai"),
        ("Kolkata", "Asia/Kolkata"),
        ("Kathmandu", "Asia/Kathmandu"),
        ("Sydney", "Australia/Sydney"),
        ("Paris", "Europe/Paris"),
        ("Sao Paulo", "America/Sao_Paulo"),
        ("Honolulu", "Pacific/Honolulu"),
        ("Auckland", "Pacific/Auckland"),
        ("Berlin", "Europe/Berlin"),
    ];
    let setup = opened(&zones);
    setup.click("place-add");
    setup.type_into("place-filter", "tokyo");
    setup.press(Key::Return);
    assert_eq!(names(&setup).len(), 12);
    assert_eq!(setup.ui().get_toast(), "You can keep up to 12 places.");
}

#[test]
fn esc_closes_the_dropdown_then_the_help_then_the_window() {
    let setup = three();
    setup.click("zone-help");
    assert!(setup.find("zone-help-popup").is_some());
    setup.press(Key::Escape);
    assert!(setup.find("zone-help-popup").is_none());
    assert!(setup.is_open());
    setup.click("place-add");
    setup.press(Key::Escape);
    assert!(!read(&setup, |d| d.get_dropdown_open()));
    assert!(setup.is_open());
    setup.press(Key::Escape);
    assert!(!setup.is_open());
}

#[test]
fn tab_a_click_outside_and_another_tab_close_the_dropdown() {
    let setup = three();
    setup.click("place-add");
    setup.press(Key::Tab);
    assert!(!read(&setup, |d| d.get_dropdown_open()));
    setup.click("place-add");
    let outside = LogicalPosition::new(700.0, 500.0);
    press_at(&setup, outside);
    release(&setup, outside);
    assert!(!read(&setup, |d| d.get_dropdown_open()));
    setup.click("place-add");
    setup.press_with(&[Key::Control], "1");
    setup.press_with(&[Key::Control], "3");
    setup.frame();
    assert!(!read(&setup, |d| d.get_dropdown_open()));
    setup.press(Key::DownArrow);
    assert_eq!(selected(&setup), 1, "the list has the keyboard");
}

#[test]
fn the_list_is_one_tab_stop_after_the_top_row() {
    let setup = three();
    // list, Now, in, time, date, add
    for _ in 0..5 {
        setup.press_with(&[Key::Shift], Key::Backtab);
    }
    setup.press("t");
    assert_eq!(read(&setup, |d| d.get_query()), "t");
}

#[test]
fn leaving_a_field_applies_it() {
    let setup = three();
    let date = setup.element("zone-time");
    let (at, size) = (date.absolute_position(), date.size());
    let inside = LogicalPosition::new(at.x + size.width - 10.0, at.y + size.height / 2.0);
    press_at(&setup, inside);
    release(&setup, inside);
    for _ in 0..5 {
        setup.press(Key::Backspace);
    }
    for c in "16:00".chars() {
        setup.press(c.to_string());
    }
    let size = setup.element("zone-time").size();
    assert_eq!(moment(&setup), "2027-03-18 16:00", "typed, field {size:?}");
    assert_eq!(label(&setup, "zone-moment"), "14:00", "not yet");
    setup.press(Key::Tab);
    assert_eq!(label(&setup, "zone-moment"), "16:00");
}

#[test]
fn a_click_or_drag_on_a_grid_picks_the_hour() {
    let setup = three();
    let start = cell(&setup, 1, 3);
    press_at(&setup, start);
    assert_eq!(selected(&setup), 1);
    assert_eq!(moment(&setup), "2027-03-18 03:00");
    let further = LogicalPosition::new(cell(&setup, 1, 20).x, start.y + 3.0);
    pointer(&setup, WindowEvent::PointerMoved { position: further });
    assert_eq!(moment(&setup), "2027-03-18 20:00");
    release(&setup, further);
    // a click on the label only selects
    let row = setup.element("place-2").absolute_position();
    let name = LogicalPosition::new(row.x + 20.0, row.y + 8.0);
    press_at(&setup, name);
    release(&setup, name);
    assert_eq!(selected(&setup), 2);
    assert_eq!(moment(&setup), "2027-03-18 20:00");
    // the axis moves the moment and leaves the selection
    let axis = setup.element("zone-moment").absolute_position();
    let at = LogicalPosition::new(cell(&setup, 0, 9).x, axis.y + 8.0);
    press_at(&setup, at);
    release(&setup, at);
    assert_eq!(moment(&setup), "2027-03-18 09:00");
    assert_eq!(selected(&setup), 2);
}

#[test]
fn a_drag_works_when_the_list_scrolls() {
    let setup = opened(&[
        HANOI,
        LONDON,
        NEW_YORK,
        ("Dubai", "Asia/Dubai"),
        ("Kolkata", "Asia/Kolkata"),
        ("Sydney", "Australia/Sydney"),
        ("Paris", "Europe/Paris"),
        ("Berlin", "Europe/Berlin"),
    ]);
    let start = cell(&setup, 1, 3);
    press_at(&setup, start);
    mock_elapsed_time(Duration::from_millis(150));
    let further = LogicalPosition::new(cell(&setup, 1, 20).x, start.y + 20.0);
    pointer(&setup, WindowEvent::PointerMoved { position: further });
    release(&setup, further);
    assert_eq!(moment(&setup), "2027-03-18 20:00");
    for _ in 0..6 {
        setup.press(Key::DownArrow);
    }
    let row = setup.element("place-7").absolute_position().y;
    assert!(row < 500.0, "scrolled into view: {row}");
}

#[test]
fn choosing_a_tab_or_bringing_the_window_forward_closes_the_overlays() {
    let setup = three();
    let closed = |how: &str| {
        assert!(!read(&setup, |d| d.get_dropdown_open()), "{how}");
        assert!(!read(&setup, |d| d.get_help_open()), "{how}");
    };
    setup.click("place-add");
    setup.press_with(&[Key::Control], "3");
    closed("the tab again");
    setup.click("zone-help");
    setup.press_with(&[Key::Control], "3");
    closed("the tab again, help");
    setup.click("zone-help");
    setup.window(crate::window::Converter::bring_forward);
    settle();
    closed("brought forward");
}

#[test]
fn the_list_takes_no_keys_under_an_overlay() {
    let setup = three();
    setup.press(Key::DownArrow);
    // opened without the keyboard leaving the list
    let ui = setup.ui();
    ui.global::<crate::ui::ZonesData<'_>>().set_help_open(true);
    settle();
    setup.press(Key::Delete);
    setup.press(Key::RightArrow);
    assert_eq!(names(&setup).len(), 3);
    assert_eq!(moment(&setup), "2027-03-18 14:00");
    ui.global::<crate::ui::ZonesData<'_>>().set_help_open(false);
    ui.global::<crate::ui::ZonesData<'_>>()
        .set_dropdown_open(true);
    setup.press(Key::Delete);
    assert_eq!(names(&setup).len(), 3);
}

#[test]
fn no_row_tooltip_shows_under_an_overlay() {
    let setup = three();
    let row = setup.element("place-1").absolute_position();
    let hover = |x: f32| {
        pointer(
            &setup,
            WindowEvent::PointerMoved {
                position: LogicalPosition::new(row.x + x, row.y + 10.0),
            },
        );
        mock_elapsed_time(Duration::from_secs(2));
        settle();
        setup.frame();
    };
    let tips = || {
        ElementHandle::find_by_accessible_label(&setup.ui(), "London (Europe/London) · UTC+00:00")
            .count()
    };
    hover(20.0);
    assert_eq!(tips(), 1, "shown without an overlay");
    assert!(setup.find("place-1-remove").is_some(), "hover actions");
    // opened from the keyboard: the pointer stays where it is
    read(&setup, |d| d.set_help_open(true));
    settle();
    setup.frame();
    assert_eq!(tips(), 0, "not over the popover");
    assert!(setup.find("place-1-remove").is_none(), "no hover actions");
}

#[test]
fn losing_the_window_does_not_apply_a_half_typed_date() {
    let setup = three();
    let field = setup.element("zone-date");
    let (at, size) = (field.absolute_position(), field.size());
    let inside = LogicalPosition::new(at.x + size.width - 10.0, at.y + size.height / 2.0);
    press_at(&setup, inside);
    release(&setup, inside);
    for _ in 0..3 {
        setup.press(Key::Backspace);
    }
    setup.desktop.focused.set(false);
    pointer(&setup, WindowEvent::WindowActiveChanged(false));
    assert_eq!(read(&setup, |d| d.get_banner()), "");
    setup.desktop.focused.set(true);
    pointer(&setup, WindowEvent::WindowActiveChanged(true));
    assert_eq!(
        read(&setup, |d| d.get_date()),
        "2027-03",
        "still being typed"
    );
    setup.press(Key::Tab);
    assert_ne!(read(&setup, |d| d.get_banner()), "", "left in the window");
}

#[test]
fn page_keys_keep_the_clock_time_across_a_skipped_hour() {
    let setup = opened(&[NEW_YORK, LONDON]);
    setup.type_into("zone-date", "2027-03-13");
    super::typed(&setup, "zone-time", "02:30");
    setup.press_with(&[Key::Control], "3");
    setup.frame();
    for (key, expected) in [
        (Key::PageDown, "14 03:30"),
        (Key::PageDown, "15 02:30"),
        (Key::PageUp, "14 03:30"),
        (Key::PageUp, "13 02:30"),
        // another move forgets it
        (Key::PageDown, "14 03:30"),
        (Key::RightArrow, "14 03:45"),
        (Key::PageDown, "15 03:45"),
    ] {
        setup.press(key);
        assert_eq!(moment(&setup), format!("2027-03-{expected}"));
    }
}

#[test]
fn a_minus_on_the_add_button_opens_the_dropdown() {
    let setup = three();
    setup.click("place-add");
    setup.press(Key::Escape);
    for sign in ["-", "−"] {
        setup.press(sign);
        assert!(read(&setup, |d| d.get_dropdown_open()), "{sign}");
        assert_eq!(read(&setup, |d| d.get_query()), sign);
        setup.press(Key::Escape);
    }
}

#[test]
fn text_typed_on_the_tab_reaches_neither_the_settings_nor_the_log() {
    use std::io::Write;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Log(Arc<Mutex<Vec<u8>>>);
    impl Write for Log {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("log").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let setup = three();
    super::typed(&setup, "zone-date", "7777-77-77x");
    super::typed(&setup, "zone-time", "88:88x");
    setup.click("place-add");
    setup.type_into("place-filter", "qzqzqz");
    setup.press(Key::Return);
    setup.press(Key::Escape);
    setup.press(Key::Escape);
    tracing::info!("the log is captured");

    let saved = format!("{:?}", setup.settings());
    let logged = String::from_utf8_lossy(&log.0.lock().expect("log")).into_owned();
    assert!(logged.contains("the log is captured"), "{logged}");
    for typed in ["7777-77-77x", "88:88x", "qzqzqz"] {
        assert!(!saved.contains(typed), "{saved}");
        assert!(!logged.contains(typed), "{logged}");
    }
}

#[test]
fn both_read_as_lines_are_live_regions() {
    let setup = three();
    for (key, id) in [("1", "unit-readas"), ("2", "time-readas")] {
        setup.press_with(&[Key::Control], key);
        setup.frame();
        assert_eq!(
            setup.element(id).accessible_live_region(),
            Some(AccessibleLiveness::Polite),
            "{id}"
        );
    }
}
