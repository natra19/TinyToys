//! Opening items: actions, the off card, launching and its failures.

use std::path::PathBuf;
use std::time::Duration;

use i_slint_backend_testing::mock_elapsed_time;
use slint::platform::Key;
use tt_core::ModuleId;
use tt_core::quick_access::text::LaunchError;
use tt_win::shell_items::{LaunchFailure, ShellTarget};

use super::fake::Setup;
use super::fixtures::{LOOSE, budget, mail};
use crate::ToolState;

#[test]
fn enter_runs_an_action_after_closing_and_giving_the_focus_back() {
    let setup = Setup::open(Some(LOOSE));
    setup.key(Key::Return);
    assert!(!setup.popup.is_open());
    assert_eq!(setup.lines(), ["restore", "run pick-color"]);
}

#[test]
fn with_motion_the_icon_pulses_first_and_a_second_enter_is_ignored() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    setup.desktop.motion.set(true);
    setup.show();
    setup.session().open_selected_for_test();
    setup.session().open_selected_for_test();
    assert_eq!(setup.qa(|qa| qa.get_pulse_id()), "qa-item-0-0");
    setup.settle();
    setup.settle();
    let faded = [
        "restore",
        "alpha 204",
        "alpha 153",
        "alpha 102",
        "alpha 51",
        "run pick-color",
    ];
    assert_eq!(setup.lines(), faded);
    assert!(!setup.popup.is_open());
}

#[test]
fn a_click_opens_the_item() {
    let setup = Setup::open(Some(LOOSE));
    setup.click("qa-item-0-1");
    assert_eq!(setup.lines(), ["restore", "run awake-toggle"]);
}

#[test]
fn an_action_of_a_tool_that_is_off_is_dimmed_and_shows_the_card() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let off = [(ModuleId::ColorPicker, ToolState::Off)];
    setup.host.tools.borrow_mut().extend(off);
    setup.show();
    assert_eq!(setup.label("qa-item-0-0"), "Pick a color, Pinned, tool off");
    setup.key(Key::Return);
    assert_eq!(setup.label("qa-card"), "Color Picker is off");
    let body = setup.element("qa-card").accessible_description();
    assert_eq!(body.as_deref(), Some("Turn it on to use “Pick a color”."));
    assert!(setup.find("qa-item-0-0").is_none(), "the board is covered");
    // focus starts on Cancel
    setup.key(Key::Return);
    assert!(setup.find("qa-card").is_none());
    setup.key(Key::Return);
    setup.key(Key::Escape);
    assert!(setup.find("qa-card").is_none());
    assert!(setup.popup.is_open());
    setup.key(Key::Return);
    setup.key(Key::Tab);
    setup.key(Key::Tab);
    setup.key(Key::Tab);
    setup.key(Key::Return);
    assert!(!setup.popup.is_open());
    assert_eq!(setup.lines(), ["page color_picker"]);
}

#[test]
fn a_tool_that_failed_says_that_it_stopped() {
    i_slint_backend_testing::init_no_event_loop();
    let setup = Setup::closed(Some(LOOSE));
    let failed = [(ModuleId::ColorPicker, ToolState::Failed)];
    setup.host.tools.borrow_mut().extend(failed);
    setup.show();
    setup.key(Key::Return);
    assert_eq!(
        setup.label("qa-card"),
        "Color Picker stopped after an error."
    );
    setup.click("qa-card-primary");
    assert_eq!(setup.lines(), ["page color_picker"]);
}

fn open_mail() -> Setup {
    let setup = Setup::open(Some(LOOSE));
    setup.click("qa-item-0-2");
    assert_eq!(setup.launched(), [mail()]);
    setup
}

#[test]
fn a_launch_that_works_closes_without_taking_the_focus_back() {
    let setup = open_mail();
    assert!(setup.popup.is_open(), "until Windows answers");
    setup.key(Key::Return);
    assert_eq!(setup.launched().len(), 1, "repeated Enter is ignored");
    setup.answer(Ok(()));
    assert!(!setup.popup.is_open());
    assert!(setup.lines().is_empty());
}

#[test]
fn a_file_is_launched_with_its_known_folder_expanded() {
    let setup = Setup::open(Some(LOOSE));
    setup.click("qa-item-0-3");
    assert_eq!(setup.launched(), [budget()]);
}

#[test]
fn launch_failures_show_their_messages_and_keep_the_popup() {
    for (error, message) in [
        (LaunchError::AccessDenied, "Windows denied access."),
        (LaunchError::NoApp, "No app can open this file."),
        (LaunchError::Other, "Windows could not start it."),
    ] {
        let setup = Setup::closed(Some(LOOSE));
        if error == LaunchError::AccessDenied {
            i_slint_backend_testing::init_no_event_loop();
        }
        setup.show();
        setup.click("qa-item-0-2");
        setup.answer(Err(LaunchFailure::Failed(error)));
        assert_eq!(
            setup.label("qa-error"),
            format!("Couldn't open “Contoso Mail”. {message}")
        );
        assert!(setup.popup.is_open());
        setup.popup.close();
    }
}

#[test]
fn a_cancelled_prompt_shows_nothing_and_not_found_shows_the_card() {
    let setup = open_mail();
    setup.answer(Err(LaunchFailure::Cancelled));
    assert!(setup.find("qa-error").is_none() && setup.find("qa-card").is_none());
    setup.click("qa-item-0-4");
    let folder = ShellTarget::Folder(PathBuf::from(r"D:\Invented\Reports"));
    assert_eq!(setup.launched()[1], folder);
    setup.answer(Err(LaunchFailure::NotFound));
    assert_eq!(setup.label("qa-card"), "Can't find “Reports”");
}

#[test]
fn a_slow_launch_closes_the_popup_and_a_late_failure_is_a_notice() {
    let setup = open_mail();
    mock_elapsed_time(Duration::from_millis(600));
    setup.settle();
    assert!(!setup.popup.is_open());
    setup.answer(Err(LaunchFailure::Failed(LaunchError::Other)));
    assert_eq!(
        setup.lines(),
        ["notice Couldn't open “Contoso Mail”. Windows could not start it."]
    );
}

#[test]
fn the_gear_closes_and_opens_quick_access_settings() {
    let setup = Setup::open(Some(LOOSE));
    assert_eq!(setup.label("qa-open-settings"), "Quick Access settings");
    setup.click("qa-open-settings");
    assert!(!setup.popup.is_open());
    assert_eq!(setup.desktop.hide_calls.get(), 1);
    assert_eq!(setup.lines(), ["quick access settings"]);
}

#[test]
fn the_rail_open_button_closes_and_opens_the_overview() {
    let setup = Setup::open(Some(LOOSE));
    assert_eq!(setup.label("qa-rail-open"), "Open TinyToys");
    setup.click("qa-rail-open");
    assert!(!setup.popup.is_open());
    assert_eq!(setup.desktop.hide_calls.get(), 1);
    assert_eq!(setup.lines(), ["app window"]);
}
