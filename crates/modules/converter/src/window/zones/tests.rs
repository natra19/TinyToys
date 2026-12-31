//! The Time zones tab through its elements, keys and pointer, with a desktop that only records.

mod interaction;

use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::Key;
use slint::{ComponentHandle, Model};
use tt_core::Module;
use tt_core::settings::{ConverterTab, Place};

use crate::module::tests::{Setup, settle};
use crate::ui::ZonesData;

const HANOI: (&str, &str) = ("Hanoi", "Asia/Ho_Chi_Minh");
const LONDON: (&str, &str) = ("London", "Europe/London");
const NEW_YORK: (&str, &str) = ("New York City", "America/New_York");

fn places(list: &[(&str, &str)]) -> Vec<Place> {
    list.iter()
        .map(|(name, zone)| Place {
            name: (*name).into(),
            zone: (*zone).into(),
        })
        .collect()
}

/// Thursday 2027-03-18, 14:00 in Hanoi.
fn opened(list: &[(&str, &str)]) -> Setup {
    let setup = Setup::opened(|settings, desktop| {
        settings.converter.last_tab = ConverterTab::Zones;
        settings.converter.places = places(list);
        desktop
            .now
            .set("2027-03-18T07:00:30Z".parse().expect("time"));
        *desktop.zone.borrow_mut() = crate::zone("Asia/Ho_Chi_Minh").expect("a zone");
    });
    setup.frame();
    setup
}

fn three() -> Setup {
    opened(&[HANOI, LONDON, NEW_YORK])
}

fn read<T>(setup: &Setup, get: impl FnOnce(&ZonesData<'_>) -> T) -> T {
    let ui = setup.ui();
    get(&ui.global::<ZonesData<'_>>())
}

fn names(setup: &Setup) -> Vec<String> {
    read(setup, |d| {
        d.get_rows().iter().map(|r| r.name.to_string()).collect()
    })
}

fn saved(setup: &Setup) -> Vec<String> {
    let converter = setup.settings().converter;
    converter.places.into_iter().map(|p| p.name).collect()
}

/// The home date and time.
fn moment(setup: &Setup) -> String {
    read(setup, |d| format!("{} {}", d.get_date(), d.get_time()))
}

fn selected(setup: &Setup) -> i32 {
    read(setup, |d| d.get_selected())
}

fn typed(setup: &Setup, id: &str, text: &str) {
    setup.type_into(id, text);
    // Enter: the field's own `accepted`
    read(setup, |d| d.invoke_commit());
    settle();
}

fn label(setup: &Setup, id: &str) -> String {
    setup
        .element(id)
        .accessible_label()
        .expect("a label")
        .to_string()
}

#[test]
fn rows_say_the_time_date_offset_and_hours_against_home() {
    let setup = three();
    assert_eq!(
        label(&setup, "place-2"),
        "New York City, 03:00, Thu 18 Mar, UTC−04:00, −11 h"
    );
    assert_eq!(
        label(&setup, "place-0"),
        "Hanoi, 14:00, Thu 18 Mar, UTC+07:00, home"
    );
    assert_eq!(moment(&setup), "2027-03-18 14:00");
    assert_eq!(label(&setup, "zone-moment"), "14:00");
    assert_eq!(
        label(&setup, "zone-overlap"),
        "No overlap in working hours on this day."
    );
}

#[test]
fn the_keys_move_the_moment_along_the_home_clock() {
    let setup = three();
    let expect = |text: &str| assert_eq!(moment(&setup), format!("2027-03-{text}"));
    setup.press(Key::RightArrow);
    expect("18 14:15");
    setup.press(Key::LeftArrow);
    setup.press(Key::LeftArrow);
    expect("18 13:45");
    setup.press_with(&[Key::Control], Key::RightArrow);
    expect("18 14:00");
    setup.press_with(&[Key::Control], Key::LeftArrow);
    expect("18 13:00");
    setup.press(Key::PageDown);
    expect("19 13:00");
    setup.press(Key::PageUp);
    setup.press(Key::PageUp);
    expect("17 13:00");
    setup.press(Key::Home);
    expect("18 14:00");
    setup.press(Key::RightArrow);
    setup.press("n");
    expect("18 14:00");
    setup.press(Key::RightArrow);
    setup.click("zone-now");
    expect("18 14:00");
}

#[test]
fn the_keys_choose_reorder_set_home_and_remove() {
    let setup = three();
    assert_eq!(selected(&setup), 0, "home");
    setup.press(Key::DownArrow);
    setup.press(Key::DownArrow);
    setup.press(Key::DownArrow);
    assert_eq!(selected(&setup), 2);
    setup.press_with(&[Key::Alt], Key::UpArrow);
    assert_eq!(names(&setup), ["Hanoi", "New York City", "London"]);
    assert_eq!(selected(&setup), 1, "the same place");
    assert_eq!(saved(&setup), names(&setup));
    setup.press_with(&[Key::Alt], Key::DownArrow);
    assert_eq!(names(&setup), ["Hanoi", "London", "New York City"]);
    setup.press(Key::UpArrow);
    setup.press("h");
    assert_eq!(setup.settings().converter.home, 1);
    assert!(label(&setup, "place-1").ends_with("home"));
    assert_eq!(moment(&setup), "2027-03-18 07:00", "London is home");
    setup.press(Key::Delete);
    assert_eq!(names(&setup).len(), 3, "home stays");
    setup.press(Key::UpArrow);
    setup.press(Key::Delete);
    assert_eq!(names(&setup), ["London", "New York City"]);
    assert_eq!(saved(&setup), names(&setup));
}

#[test]
fn a_removed_place_can_be_undone_for_six_seconds() {
    let setup = three();
    setup.press(Key::DownArrow);
    setup.press(Key::Delete);
    assert_eq!(setup.ui().get_toast(), "Removed London");
    assert_eq!(setup.ui().get_toast_action(), "Undo");
    setup.ui().invoke_toast_used();
    settle();
    assert_eq!(names(&setup), ["Hanoi", "London", "New York City"]);
    assert_eq!(saved(&setup), names(&setup));
    assert_eq!(selected(&setup), 1);

    setup.press(Key::Delete);
    setup.frame();
    mock_elapsed_time(Duration::from_millis(5900));
    assert_eq!(setup.ui().get_toast(), "Removed London");
    mock_elapsed_time(Duration::from_millis(200));
    settle();
    assert_eq!(setup.ui().get_toast(), "");
}

#[test]
fn a_skipped_time_changes_nothing_until_answered() {
    let setup = opened(&[NEW_YORK, LONDON]);
    let before = moment(&setup);
    let column = read(&setup, |d| d.get_column());
    setup.type_into("zone-date", "2027-03-14");
    typed(&setup, "zone-time", "02:30");
    assert_eq!(
        read(&setup, |d| d.get_banner()),
        "02:30 on 2027-03-14 does not exist in New York City: the clocks skip it. Choose one."
    );
    assert_eq!(label(&setup, "zone-choice-0"), "Use 01:30 (UTC−05:00)");
    assert_eq!(label(&setup, "zone-choice-1"), "Use 03:30 (UTC−04:00)");
    assert_eq!(read(&setup, |d| d.get_column()), column);
    assert_eq!(label(&setup, "zone-moment"), &before[11..]);
    assert_eq!(moment(&setup), "2027-03-14 02:30", "as typed");
    assert_eq!(setup.desktop.armed(), None);
    setup.click("zone-choice-1");
    assert_eq!(moment(&setup), "2027-03-14 03:30");
    assert_eq!(read(&setup, |d| d.get_banner()), "");
    assert_eq!(read(&setup, |d| d.get_columns()), 23);
    setup.press(Key::LeftArrow);
    assert_eq!(
        moment(&setup),
        "2027-03-14 03:15",
        "the list has the keyboard"
    );
}

#[test]
fn a_repeated_time_asks_which_one() {
    let setup = opened(&[NEW_YORK, LONDON]);
    setup.type_into("zone-date", "2027-11-07");
    typed(&setup, "zone-time", "01:30");
    assert_eq!(label(&setup, "zone-choice-0"), "Earlier (UTC−04:00)");
    setup.click("zone-choice-1");
    assert_eq!(read(&setup, |d| d.get_columns()), 25);
    assert!(label(&setup, "place-0").contains("UTC−05:00"));
}

#[test]
fn unreadable_fields_keep_the_moment_and_say_why() {
    let setup = three();
    typed(&setup, "zone-time", "25h");
    assert_eq!(
        read(&setup, |d| d.get_banner()),
        "Enter a date as YYYY-MM-DD and a time as HH:MM."
    );
    assert_eq!(label(&setup, "zone-moment"), "14:00");
    setup.click("zone-now");
    assert_eq!(read(&setup, |d| d.get_banner()), "");
    assert_eq!(moment(&setup), "2027-03-18 14:00");
}

#[test]
fn typed_values_are_read_on_the_clock_of_the_chosen_place() {
    let setup = three();
    read(&setup, |d| d.invoke_zone_requested(1));
    settle();
    assert_eq!(moment(&setup), "2027-03-18 07:00");
    typed(&setup, "zone-time", "09:00");
    assert_eq!(label(&setup, "zone-moment"), "16:00");
}

#[test]
fn the_minute_tick_follows_only_an_unmoved_moment() {
    let setup = three();
    assert_eq!(setup.desktop.armed(), Some(Duration::from_millis(30_020)));
    setup.desktop.fire();
    settle();
    assert_eq!(moment(&setup), "2027-03-18 14:01");
    setup.press(Key::RightArrow);
    assert_eq!(setup.desktop.armed(), None);
    setup.press("N");
    assert!(setup.desktop.armed().is_some());
    setup.press_with(&[Key::Control], "1");
    assert_eq!(setup.desktop.armed(), None);
}

#[test]
fn the_first_run_list_is_saved_only_when_changed() {
    let setup = opened(&[]);
    assert_eq!(names(&setup).len(), 3);
    setup.press(Key::DownArrow);
    setup.press(Key::RightArrow);
    assert!(saved(&setup).is_empty());
    setup.press_with(&[Key::Alt], Key::DownArrow);
    assert_eq!(saved(&setup), names(&setup));
}

#[test]
fn the_list_is_kept_for_the_next_opening_and_hours_apply_at_once() {
    let mut setup = three();
    setup.press(Key::DownArrow);
    setup.press("H");
    setup.press(Key::Escape);
    let settings = setup.settings();
    setup.module.settings_changed(&settings);
    setup.module.on_action(crate::module::SHOW);
    settle();
    setup.frame();
    assert!(label(&setup, "place-1").ends_with("home"));

    let mut settings = setup.settings();
    settings.converter.work_start = 0;
    settings.converter.work_end = 24;
    setup.module.settings_changed(&settings);
    settle();
    assert_eq!(
        label(&setup, "zone-overlap"),
        "Everyone is working 00:00 to 24:00 London time"
    );
}

#[test]
fn copy_as_text_writes_one_line_per_place() {
    let setup = opened(&[HANOI, LONDON]);
    setup.click("zone-copy");
    assert_eq!(
        setup.desktop.last_copy().as_deref(),
        Some("Hanoi: Thu 2027-03-18 14:00 (UTC+07:00)\r\nLondon: Thu 2027-03-18 07:00 (UTC+00:00)")
    );
}
