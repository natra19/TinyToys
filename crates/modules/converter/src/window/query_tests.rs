//! The Units tab through its elements: reading a query, copying, errors and the locale.

use slint::platform::Key;
use tt_core::units::Separators;

use crate::module::tests::{Setup, settle};

fn setup() -> Setup {
    Setup::opened(|_, _| {})
}

/// The input, the result and the read-as line.
fn shown(setup: &Setup) -> (String, String, String) {
    setup.units(|u| {
        (
            u.get_query().into(),
            u.get_to_text().into(),
            u.get_read_as().into(),
        )
    })
}

#[test]
fn a_query_with_a_target_fills_the_result_and_hides_the_common_units() {
    let setup = setup();
    setup.type_into("unit-query", "5 ft 3 in to cm");
    let (input, result, read_as) = shown(&setup);
    assert_eq!(
        (input.as_str(), result.as_str()),
        ("5 ft 3 in to cm", "160.02")
    );
    assert_eq!(read_as, "Read as: 5 ft + 3 in (63 in) to cm");
    assert!(!setup.units(|u| u.get_show_common()));
    assert!(setup.find("common-m").is_none());
}

#[test]
fn without_a_target_the_common_units_are_shown_and_a_click_copies() {
    let setup = setup();
    setup.type_into("unit-query", "10km");
    assert_eq!(shown(&setup).1, "≈ 6.213711922");
    let metre = setup.element("common-m");
    assert_eq!(metre.accessible_label().as_deref(), Some("metre 10,000 m"));
    setup.click("common-m");
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("10000"));
}

#[test]
fn enter_copies_the_number_and_shift_enter_adds_the_unit() {
    let setup = setup();
    assert_eq!(
        setup.element("copy-number").accessible_enabled(),
        Some(false)
    );
    setup.type_into("unit-query", "5'3\" to cm");
    // the keyboard is still in the input
    setup.press(Key::Return);
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("160.02"));
    setup.press_with(&[Key::Shift], Key::Return);
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("160.02 cm"));
    setup.click("copy-number");
    assert_eq!(setup.desktop.copies.borrow().len(), 3);
}

#[test]
fn the_toast_says_what_was_copied_or_that_it_failed() {
    let setup = setup();
    let toast = |setup: &Setup, text: &str, written| {
        setup.window(|w| w.copied(text, written));
        settle();
        String::from(setup.ui().get_toast())
    };
    assert_eq!(toast(&setup, "160.02", true), "Copied 160.02");
    assert_eq!(toast(&setup, "a\r\nb", true), "Copied 2 lines");
    assert_eq!(toast(&setup, "1", false), "Couldn't copy.");
}

#[test]
fn every_unit_error_has_its_message_and_no_result() {
    let setup = setup();
    let cases = [
        ("abc", "Couldn't read “abc”."),
        ("5 zorg", "Unknown unit “zorg”."),
        ("1 kg to m", "Can't convert mass to length."),
        ("5 ft 3 kg", "Add units of the same kind."),
        ("0 l/100km to mpg", "Fuel use must be above zero."),
        ("1e999 km to m", "Out of range."),
        ("1e999", "Out of range."),
    ];
    for (query, message) in cases {
        setup.type_into("unit-query", query);
        assert_eq!(shown(&setup).2, message, "{query}");
        assert!(setup.units(|u| u.get_read_as_error()), "{query}");
        assert!(!setup.units(|u| u.get_can_copy()), "{query}");
    }
    setup.type_into("unit-query", "1..2");
    assert_eq!(shown(&setup).1, "Not available");
}

#[test]
fn a_temperature_under_zero_kelvin_is_noted() {
    let setup = setup();
    setup.type_into("unit-query", "-500 c to f");
    assert_eq!(setup.units(|u| u.get_note()), "Below absolute zero.");
    assert!(setup.units(|u| u.get_can_copy()));
}

#[test]
fn the_locale_reads_and_writes_the_numbers() {
    let setup = Setup::opened(|_, desktop| {
        desktop.separators.set(Separators {
            decimal: ',',
            group: Some('.'),
        });
    });
    setup.type_into("unit-query", "1,5 km to m");
    assert_eq!(shown(&setup).1, "1.500");
    setup.press(Key::Return);
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("1500"));
    setup.type_into("unit-query", "1.500 m to km");
    assert_eq!(shown(&setup).1, "1,5");
}

#[test]
fn read_as_shows_the_number_as_understood() {
    let setup = setup();
    for (typed, read_as) in [
        ("1.00000000001", "Read as: 1.00000000001 km"),
        ("1234567890123", "Read as: 1,234,567,890,123 km"),
        ("1000000000000.4", "Read as: 1,000,000,000,000.4 km"),
    ] {
        setup.type_into("unit-query", typed);
        assert_eq!(shown(&setup).2, read_as);
    }
}
