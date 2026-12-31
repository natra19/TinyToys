//! The Options menu: it stays open, marks its button, takes Esc first and gives the keyboard
//! back.

use slint::platform::Key;
use tt_core::settings::Whitespace;

use super::*;

fn menu_open(setup: &Setup) -> bool {
    data(setup, |d| d.get_menu_open())
}

fn open() -> Setup {
    let setup = compared("A  b\nc", "a b\nc");
    setup.click("cf-options");
    setup
}

fn checked(setup: &Setup, id: &str) -> bool {
    setup.element(id).accessible_checked() == Some(true)
}

/// What the Options button is marked with: its tooltip and its description.
fn hint(setup: &Setup) -> String {
    let button = setup.element("cf-options");
    let hint = data(setup, |d| d.get_options_changed().to_string());
    assert_eq!(button.accessible_description().unwrap_or_default(), hint);
    hint
}

#[test]
fn a_switch_applies_and_leaves_the_menu_open() {
    let setup = open();
    assert!(menu_open(&setup));
    assert_eq!(
        setup.element("cf-options").accessible_expanded(),
        Some(true)
    );
    assert!(!checked(&setup, "menu-ignore-case"));
    assert!(checked(&setup, "menu-ignore-eol") && checked(&setup, "menu-collapse"));
    setup.click("menu-ignore-case");
    assert!(menu_open(&setup));
    assert!(checked(&setup, "menu-ignore-case"));
    assert!(setup.host.settings.borrow().compare_format.ignore_case);
    setup.click("menu-ignore-case");
    assert!(!checked(&setup, "menu-ignore-case"));
}

#[test]
fn whitespace_is_one_of_three() {
    let setup = open();
    let chosen = |setup: &Setup| {
        ["keep", "trailing", "all"].map(|w| checked(setup, &format!("menu-whitespace-{w}")))
    };
    assert_eq!(chosen(&setup), [true, false, false]);
    setup.click("menu-whitespace-all");
    assert_eq!(chosen(&setup), [false, false, true]);
    assert_eq!(
        setup.host.settings.borrow().compare_format.whitespace,
        Whitespace::All
    );
    setup.click("menu-whitespace-all");
    assert_eq!(
        chosen(&setup),
        [false, false, true],
        "no way to choose none"
    );
}

#[test]
fn the_button_says_what_differs_from_the_default() {
    let setup = open();
    assert_eq!(hint(&setup), "");
    for (id, says) in [
        ("menu-as-json", "Changed: Compare as JSON"),
        ("menu-ignore-case", "Changed: Ignore case"),
        ("menu-ignore-eol", "Changed: Ignore line endings off"),
        ("menu-collapse", "Changed: Collapse unchanged off"),
        (
            "menu-whitespace-trailing",
            "Changed: Whitespace: ignore trailing",
        ),
        ("menu-whitespace-all", "Changed: Whitespace: ignore all"),
    ] {
        setup.click(id);
        assert_eq!(hint(&setup), says);
        // back to the default: a switch toggles, whitespace goes to Compare all
        setup.click(if id.starts_with("menu-whitespace") {
            "menu-whitespace-keep"
        } else {
            id
        });
        assert_eq!(hint(&setup), "", "{id}");
    }
    setup.click("menu-ignore-case");
    setup.click("menu-whitespace-all");
    assert_eq!(hint(&setup), "Changed: Ignore case, Whitespace: ignore all");
}

#[test]
fn escape_closes_the_menu_before_anything_else() {
    let setup = open();
    setup.key(&[], Key::Escape);
    assert!(!menu_open(&setup));
    assert_eq!(stage(&setup), 1, "the result stays");
    assert!(setup.find("menu-as-json").is_none());
    setup.key(&[], Key::Escape);
    assert_eq!(stage(&setup), 0);
}

#[test]
fn closing_the_menu_gives_the_keyboard_back_to_the_button() {
    for key in [Key::Escape, Key::Tab] {
        let setup = open();
        setup.key(&[], key);
        assert!(!menu_open(&setup));
        // Space presses what has the keyboard
        setup.key(&[], " ");
        assert!(menu_open(&setup), "{key:?}");
    }
}

#[test]
fn the_menu_works_by_keyboard() {
    let setup = open();
    // from Compare as JSON down to Ignore case
    setup.key(&[], Key::DownArrow);
    setup.key(&[], Key::Return);
    assert!(menu_open(&setup));
    assert!(checked(&setup, "menu-ignore-case"));
    setup.key(&[], " ");
    assert!(!checked(&setup, "menu-ignore-case"));
}

/// A comparison that fails with the menu open sends the tab to the inputs; the keyboard stays.
#[test]
fn a_new_stage_does_not_take_the_keyboard_from_the_menu() {
    let setup = compared("x", "y");
    setup.click("cf-options");
    setup.click("menu-as-json");
    assert_eq!(stage(&setup), 0);
    assert!(menu_open(&setup));
    setup.key(&[], Key::Return);
    assert_eq!(stage(&setup), 0);
    assert_eq!(hint(&setup), "", "Return toggled it off again");
}
