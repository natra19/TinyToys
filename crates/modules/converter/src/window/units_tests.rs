//! The Units tab through its elements: the combined input, row by row of the spec's table.

use slint::ComponentHandle;
use slint::Model;
use slint::platform::Key;
use tt_core::units::Separators;

use crate::module::tests::{Setup, settle};
use crate::ui::UnitsData;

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

fn value(setup: &Setup, id: &str) -> String {
    let element = setup.element(id);
    element.accessible_value().expect("a value").into()
}

/// The list of the From select.
fn from_entries(setup: &Setup) -> Vec<String> {
    setup.units(|u| u.get_from_units().iter().map(String::from).collect())
}

fn choose(setup: &Setup, run: impl FnOnce(&UnitsData<'_>)) {
    let ui = setup.ui();
    run(&ui.global::<UnitsData<'_>>());
    settle();
}

// indices of the length units
const CM: i32 = 3;
const M: i32 = 4;
const IN: i32 = 6;

#[test]
fn a_plain_number_is_read_in_the_from_unit() {
    let setup = setup();
    for typed in ["12", "1,5", "1e3"] {
        setup.type_into("unit-query", typed);
        assert!(!setup.units(|u| u.get_read_as_error()), "{typed}");
    }
    setup.type_into("unit-query", "12");
    let (input, result, read_as) = shown(&setup);
    assert_eq!((input.as_str(), read_as.as_str()), ("12", "Read as: 12 km"));
    assert_eq!(result, "≈ 7.456454307");
    assert!(setup.units(|u| u.get_show_common()));
    assert!(setup.find("common-m").is_some());
}

#[test]
fn a_bad_number_says_so_and_other_text_gets_the_grammar() {
    let setup = setup();
    for (typed, message) in [
        ("1..2", "Couldn't read “1..2”. Use . for decimals."),
        ("-1,2,3", "Couldn't read “-1,2,3”. Use . for decimals."),
        ("abc", "Couldn't read “abc”."),
        ("5 zorg", "Unknown unit “zorg”."),
    ] {
        setup.type_into("unit-query", typed);
        assert_eq!(shown(&setup).2, message, "{typed}");
        assert_eq!(shown(&setup).0, typed, "as typed");
    }
}

#[test]
fn an_apostrophe_after_a_number_is_feet_where_it_also_groups() {
    let setup = Setup::opened(|_, desktop| {
        desktop.separators.set(Separators {
            decimal: '.',
            group: Some('\''),
        });
    });
    setup.type_into("unit-query", "5'");
    assert_eq!(shown(&setup).2, "Read as: 5 ft");
}

#[test]
fn a_new_from_unit_reads_the_same_number() {
    let setup = setup();
    setup.type_into("unit-query", "12");
    choose(&setup, |d| d.invoke_from_unit_requested(M));
    let (input, _, read_as) = shown(&setup);
    assert_eq!((input.as_str(), read_as.as_str()), ("12", "Read as: 12 m"));
}

#[test]
fn a_new_from_unit_turns_typed_units_into_the_number_they_add_up_to() {
    let setup = setup();
    setup.type_into("unit-query", "5 ft 3 in to cm");
    choose(&setup, |d| d.invoke_from_unit_requested(M + 1));
    let (input, result, read_as) = shown(&setup);
    assert_eq!(input, "63", "the target clause is dropped");
    assert_eq!(
        (result.as_str(), read_as.as_str()),
        ("6,300", "Read as: 63 m")
    );
    assert_eq!(value(&setup, "unit-to"), "cm · centimetre");
    assert!(setup.units(|u| u.get_show_common()));
}

#[test]
fn the_rounded_number_keeps_the_exact_value_behind_it() {
    let setup = setup();
    setup.type_into("unit-query", "1234567890123 m");
    choose(&setup, |d| d.invoke_to_unit_requested(CM));
    assert_eq!(shown(&setup).0, "1234567890123 m", "no target to drop");
    assert_eq!(shown(&setup).2, "Read as: 1,234,567,890,123 metres");
    choose(&setup, |d| d.invoke_from_unit_requested(CM));
    assert_eq!(shown(&setup).0, "1,234,567,890,000", "the number rounds");
    assert_eq!(shown(&setup).2, "Read as: 1,234,567,890,123 cm");
}

#[test]
fn several_typed_units_have_their_own_from_entry_and_their_sum() {
    let setup = setup();
    setup.type_into("unit-query", "5 ft 3 in");
    assert_eq!(value(&setup, "unit-from"), "ft + in");
    assert_eq!(from_entries(&setup)[0], "ft + in");
    assert_eq!(shown(&setup).2, "Read as: 5 ft + 3 in (63 in)");
    choose(&setup, |d| d.invoke_from_unit_requested(0));
    assert_eq!(
        shown(&setup).0,
        "5 ft 3 in",
        "the entry only says what is typed"
    );
    // the entry before the units shifts them by one: the smallest unit itself
    choose(&setup, |d| d.invoke_from_unit_requested(IN + 1));
    assert_eq!(shown(&setup).0, "63");
    assert_eq!(value(&setup, "unit-from"), "in · inch");
    assert_eq!(from_entries(&setup)[0], "nm · nanometre");

    setup.type_into("unit-query", "5 ft 3 ft");
    assert_eq!(value(&setup, "unit-from"), "ft · foot", "one unit only");
    setup.type_into("unit-query", "1 h 30 min 20 s");
    assert_eq!(value(&setup, "unit-from"), "h + min + s");
    setup.type_into("unit-query", "1 uk gal 2 uk pt");
    assert_eq!(from_entries(&setup)[0], "UK gal + UK pt");
}

#[test]
fn a_new_to_unit_removes_the_target_from_the_text() {
    let setup = setup();
    for (typed, left) in [
        ("5 ft 3 in to cm", "5 ft 3 in"),
        ("10 km=mi", "10 km"),
        ("10 ft in", "10 ft"),
        ("5 in in cm", "5 in"),
    ] {
        setup.type_into("unit-query", typed);
        assert!(!setup.units(|u| u.get_show_common()), "{typed}");
        choose(&setup, |d| d.invoke_to_unit_requested(M));
        assert_eq!(shown(&setup).0, left, "{typed}");
        assert_eq!(value(&setup, "unit-to"), "m · metre", "{typed}");
        assert!(setup.units(|u| u.get_show_common()), "{typed}");
    }
}

#[test]
fn a_target_that_gave_the_text_its_meaning_leaves_the_number() {
    let setup = setup();
    setup.type_into("unit-query", "2 oz to ml");
    // alone, `2 oz` would be a mass
    choose(&setup, |d| d.invoke_to_unit_requested(1)); // L
    assert_eq!(shown(&setup).0, "2");
    assert_eq!(value(&setup, "unit-from"), "fl oz · US fluid ounce");
    assert_eq!(value(&setup, "unit-to"), "L · litre");
}

#[test]
fn a_new_to_unit_without_a_target_keeps_the_text_and_the_choice() {
    let setup = setup();
    setup.type_into("unit-query", "5 km");
    // the source's own unit
    choose(&setup, |d| d.invoke_to_unit_requested(M + 1));
    assert_eq!(shown(&setup).0, "5 km");
    assert_eq!(value(&setup, "unit-to"), "km · kilometre");
    assert_eq!(shown(&setup).1, "5");
}

#[test]
fn swap_exchanges_the_units_and_the_old_result_becomes_the_input() {
    let setup = setup();
    setup.type_into("unit-query", "100");
    assert_eq!(shown(&setup).1, "≈ 62.13711922");
    setup.click("unit-swap");
    let (input, result, _) = shown(&setup);
    assert_eq!(input, "62.13711922");
    assert_eq!(
        result, "100",
        "from the exact old result, not the rounded text"
    );
    assert_eq!(value(&setup, "unit-from"), "mi · mile");
    setup.press_with(&[Key::Control, Key::Shift], "S");
    assert_eq!(value(&setup, "unit-from"), "km · kilometre");
    assert_eq!(shown(&setup).0, "100");
}

#[test]
fn swap_after_a_target_or_an_edited_result_leaves_a_plain_number() {
    let setup = setup();
    setup.type_into("unit-query", "5 ft 3 in to cm");
    setup.click("unit-swap");
    assert_eq!(shown(&setup).0, "160.02");
    assert_eq!(shown(&setup).1, "63");

    setup.type_into("value-to", "254");
    setup.click("unit-swap");
    let (input, result, _) = shown(&setup);
    assert_eq!(
        (input.as_str(), result.as_str()),
        ("254", "645.16"),
        "in to cm"
    );
}

#[test]
fn use_switches_the_unit_and_leaves_the_text_until_the_next_key() {
    let setup = setup();
    setup.type_into("unit-query", "1 ton to kg");
    assert_eq!(shown(&setup).1, "907.18474");
    let first = setup.element("unit-alt-0").accessible_label();
    assert_eq!(first.as_deref(), Some("Use tonne"));
    setup.click("unit-alt-0");
    assert_eq!(shown(&setup).0, "1 ton to kg");
    assert_eq!(shown(&setup).1, "1,000");
    assert_eq!(value(&setup, "unit-from"), "t · tonne");
    // the keyboard is back in the input
    setup.press(Key::Return);
    assert_eq!(setup.desktop.last_copy().as_deref(), Some("1000"));
    setup.type_into("unit-query", "2 ton to kg");
    assert_eq!(shown(&setup).1, "1,814.36948", "read afresh");
    choose(&setup, |d| d.invoke_from_unit_requested(1));
    assert!(
        setup.find("unit-alt-0").is_none(),
        "a picked unit offers none"
    );
}

#[test]
fn an_edited_result_is_the_source_until_the_input_is_focused() {
    let setup = setup();
    setup.type_into("unit-query", "10 km");
    // the keyboard leaves the input, as it does when the result is edited
    setup.press(Key::Tab);
    setup.type_into("value-to", "2,50");
    let (input, result, read_as) = shown(&setup);
    assert_eq!(result, "2,50", "as typed");
    assert_eq!(input, "4.02336");
    assert_eq!(read_as, "Read as: 2.5 mi");
    choose(&setup, |d| d.invoke_to_unit_requested(M));
    assert_eq!(shown(&setup).1, "2,50");
    assert_eq!(shown(&setup).0, "0.0025", "the input is computed");

    setup.click("unit-query");
    choose(&setup, |d| d.invoke_to_unit_requested(CM));
    let (input, result, _) = shown(&setup);
    assert_eq!(input, "0.0025", "now the source");
    assert_eq!(result, "250");
}

#[test]
fn a_computed_input_shows_that_it_is_rounded_and_reads_exactly() {
    let setup = setup();
    setup.press(Key::Tab);
    setup.type_into("value-to", "1");
    assert_eq!(shown(&setup).0, "1.609344");
    setup.type_into("value-to", "100000000001");
    assert_eq!(shown(&setup).0, "≈ 160,934,400,000");
    setup.click("unit-query");
    let read_as = shown(&setup).2;
    assert!(
        read_as.starts_with("Read as: 160,934,400,001."),
        "{read_as}"
    );
    assert!(!setup.units(|u| u.get_read_as_error()));
}

#[test]
fn a_category_starts_from_one_of_its_first_unit() {
    let setup = setup();
    setup.type_into("unit-query", "2 km");
    choose(&setup, |d| d.invoke_to_unit_requested(CM));
    assert_eq!(shown(&setup).1, "200,000");
    setup.click("category-1"); // mass
    let (input, result, _) = shown(&setup);
    assert_eq!((input.as_str(), result.as_str()), ("1", "≈ 2.204622622"));
    assert_eq!(value(&setup, "unit-from"), "kg · kilogram");
    setup.click("category-0");
    assert_eq!(value(&setup, "unit-from"), "km · kilometre");
    assert_eq!(value(&setup, "unit-to"), "cm · centimetre", "the last To");
}

#[test]
fn an_empty_input_says_what_to_type_and_keeps_the_selects() {
    let setup = setup();
    let hint = "Type a number, or a value with units like 5 ft 3 in.";
    assert_eq!(shown(&setup).2, hint);
    choose(&setup, |d| d.invoke_from_unit_requested(M));
    choose(&setup, |d| d.invoke_to_unit_requested(CM));
    setup.type_into("unit-query", "2");
    assert_eq!(shown(&setup).1, "200");
    setup.type_into("unit-query", "");
    assert_eq!(shown(&setup).1, "");
    assert_eq!(shown(&setup).2, hint);
    assert!(!setup.units(|u| u.get_can_copy()));
    assert!(setup.find("common-m").is_none());
}
