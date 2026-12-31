//! The two tabs through their elements and keys, with a desktop that only records.

use super::fake::Fake;
use crate::module::tests::{Setup, settle};
use slint::ComponentHandle;
use slint::Model;
use slint::platform::Key;

fn setup() -> Setup {
    Setup::opened(|_, _| {})
}

fn new_york(desktop: &Fake) {
    *desktop.zone.borrow_mut() = crate::zone("America/New_York").expect("a zone");
}

#[test]
fn tabs_answer_to_control_keys() {
    let setup = setup();
    let tab = |setup: &Setup| setup.ui().get_tab();
    setup.press_with(&[Key::Control], "3");
    assert_eq!(tab(&setup), 2);
    assert!(setup.find("place-list").is_some());
    setup.press_with(&[Key::Control], Key::Tab);
    assert_eq!(tab(&setup), 0);
    setup.press_with(&[Key::Control, Key::Shift], Key::Tab);
    assert_eq!(tab(&setup), 2);
    setup.press_with(&[Key::Control], "2");
    assert_eq!(tab(&setup), 1);
    assert!(setup.find("unit-query").is_none(), "only the shown tab");
    setup.press("5");
    assert_eq!(setup.time(|t| t.get_instant()), "5");
}

fn time_setup() -> Setup {
    let setup = setup();
    setup.press_with(&[Key::Control], "2");
    setup
}

fn row(setup: &Setup, id: &str) -> Option<String> {
    let element = setup.find(id)?;
    element.accessible_label().map(String::from)
}

fn line(setup: &Setup) -> (String, bool) {
    setup.time(|t| (t.get_line().into(), t.get_line_error()))
}

#[test]
fn a_unix_time_is_shown_in_every_notation_and_copied_from_the_list() {
    let setup = time_setup();
    assert_eq!(
        setup.time(|t| t.get_empty_text()),
        "Type a Unix time or a date to convert it."
    );
    setup.type_into("time-input", "1798761600");
    assert_eq!(line(&setup).0, "Read as: Unix seconds");
    assert_eq!(
        row(&setup, "time-out-iso-8601-utc").as_deref(),
        Some("ISO 8601 UTC 2027-01-01T00:00:00Z")
    );
    setup.click("time-out-iso-8601-utc");
    assert_eq!(
        setup.desktop.last_copy().as_deref(),
        Some("2027-01-01T00:00:00Z")
    );
    assert!(setup.find("time-unit-ms").is_some());
    setup.click("time-unit-ms");
    assert_eq!(line(&setup).0, "Read as: Unix milliseconds");
    setup.type_into("time-input", "2027-01-01T09:30:00Z");
    assert!(setup.find("time-unit-ms").is_none(), "only for numbers");
}

#[test]
fn a_bad_time_says_why() {
    let setup = time_setup();
    for (input, message) in [
        ("soon", "Couldn't read this. Try 1798761600"),
        ("12345678901234567890", "Too many digits for a Unix time."),
        ("2027-02-30", "This date or time does not exist."),
        (
            "2027-01-01 10:00 [Mars/Base]",
            "Unknown time zone “Mars/Base”.",
        ),
    ] {
        setup.type_into("time-input", input);
        let (text, error) = line(&setup);
        assert!(text.starts_with(message), "{input}: {text}");
        assert!(error);
        assert_eq!(setup.time(|t| t.get_empty_text()), "Not available");
        assert_eq!(setup.time(|t| t.get_rows().row_count()), 0);
    }
}

#[test]
fn a_skipped_time_asks_and_shows_nothing_until_answered() {
    let setup = Setup::opened(|_, desktop| new_york(desktop));
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "2027-03-14 02:30");
    let question = setup.time(|t| t.get_question());
    assert!(question.contains("does not exist"), "{question}");
    assert_eq!(setup.time(|t| t.get_rows().row_count()), 0);
    assert_eq!(
        setup.time(|t| t.get_empty_text()),
        "Not available until you choose a time."
    );
    setup.click("time-choice-1");
    assert_eq!(setup.time(|t| t.get_question()), "");
    assert_eq!(
        row(&setup, "time-out-iso-8601-utc").as_deref(),
        Some("ISO 8601 UTC 2027-03-14T07:30:00Z")
    );
    // the keyboard is on the results
    setup.press(Key::DownArrow);
    setup.press(Key::Return);
    assert_eq!(
        setup.desktop.last_copy().as_deref(),
        Some("2027-03-14 07:30:00")
    );
}

#[test]
fn a_repeated_time_asks_and_the_answer_is_dropped_with_the_text() {
    let setup = Setup::opened(|_, desktop| new_york(desktop));
    setup.press_with(&[Key::Control], "2");
    setup.type_into("time-input", "2027-11-07 01:30");
    assert!(setup.time(|t| t.get_question()).contains("happens twice"));
    setup.click("time-choice-0");
    assert_eq!(
        row(&setup, "time-out-iso-8601-utc").as_deref(),
        Some("ISO 8601 UTC 2027-11-07T05:30:00Z")
    );
    setup.type_into("time-input", "2027-11-07 01:31");
    assert!(setup.time(|t| t.get_question()).contains("happens twice"));
}

#[test]
fn durations_differences_and_adding() {
    let setup = time_setup();
    setup.click("time-mode-duration");
    assert_eq!(
        setup.time(|t| t.get_empty_text()),
        "Type a duration, for example 90m."
    );
    setup.type_into("duration-input", "100000");
    assert_eq!(
        row(&setup, "time-out-duration").as_deref(),
        Some("Duration 1 d 3 h 46 min 40 s")
    );
    setup.type_into("duration-input", "1y");
    assert!(line(&setup).0.starts_with("Years and months"));
    assert_eq!(
        setup.desktop.armed(),
        None,
        "nothing here follows the clock"
    );

    setup.click("time-mode-difference");
    assert_eq!(setup.time(|t| t.get_empty_text()), "Enter two dates.");
    setup.type_into("diff-from", "2027-03-01");
    setup.type_into("diff-to", "2027-01-31");
    assert_eq!(line(&setup).0, "To is before From.");
    assert_eq!(
        row(&setup, "time-out-calendar-difference").as_deref(),
        Some("Calendar difference 1 month, 1 day")
    );
    setup.type_into("diff-to", "later");
    assert!(line(&setup).0.starts_with("Enter a date"));

    setup.click("time-mode-add");
    assert_eq!(
        setup.time(|t| t.get_empty_text()),
        "Enter a start date and an amount."
    );
    assert_eq!(line(&setup).0, "Units: y mo w d h m s");
    setup.type_into("add-start", "2027-01-31 12:00");
    setup.type_into("add-amount", "1mo");
    assert_eq!(line(&setup).0, "Limited to the end of the month.");
    assert_eq!(
        row(&setup, "time-out-local").as_deref(),
        Some("Local 2027-02-28 12:00")
    );
    setup
        .ui()
        .global::<crate::ui::TimeData<'_>>()
        .invoke_sign_requested(1);
    settle();
    assert_eq!(
        row(&setup, "time-out-local").as_deref(),
        Some("Local 2026-12-31 12:00")
    );
    setup.type_into("add-amount", "lots");
    assert!(line(&setup).0.starts_with("Couldn't read this. Try 1y"));
}

#[test]
fn a_skipped_difference_field_asks_for_that_field() {
    let setup = Setup::opened(|_, desktop| new_york(desktop));
    setup.press_with(&[Key::Control], "2");
    setup.click("time-mode-difference");
    setup.type_into("diff-from", "2027-03-13 02:30");
    setup.type_into("diff-to", "2027-03-14 02:30");
    assert!(setup.time(|t| t.get_question()).contains("2027-03-14"));
    setup.click("time-choice-0");
    assert_eq!(
        row(&setup, "time-out-total-hours").as_deref(),
        Some("Total hours 23")
    );
}

#[test]
fn now_is_captured_when_typed() {
    let setup = time_setup();
    setup.click("time-now");
    let unix = row(&setup, "time-out-unix-seconds");
    setup.desktop.fire();
    settle();
    assert_eq!(row(&setup, "time-out-unix-seconds"), unix);
}
