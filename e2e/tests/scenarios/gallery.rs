//! The harness against the widget gallery: Slint elements are found, read and operated.

use std::process::Command;

use e2e::{Desk, built_exe, wait_for, wait_until, windows_of};
use tt_win::test_support::ChildProcess;

#[test]
#[ignore = "uses the real desktop"]
fn g01_elements_are_found_read_and_operated() {
    let Some(desk) = Desk::acquire("G-01") else {
        return;
    };
    let mut command = Command::new(built_exe("examples/gallery.exe"));
    let gallery = ChildProcess::spawn(&mut command).expect("gallery");
    let window = wait_for("the gallery window", || {
        windows_of(gallery.pid())
            .into_iter()
            .find(|window| window.try_element("primary").is_some())
    });

    assert_eq!(window.element("primary").name(), "Primary");
    window.element("primary").invoke();
    assert!(!window.element("disabled-button").is_enabled());
    assert!(window.element("switch").toggled() == Some(true));
    window.element("switch").toggle();
    wait_until("the switch to be off", || {
        window.element("switch").toggled() == Some(false)
    });
    window.element("mode-forever").select();
    wait_until("the radio button to be selected", || {
        window.element("mode-forever").selected() == Some(true)
    });
    assert_eq!(
        window.element("shortcut-keys").value().as_deref(),
        Some("Set")
    );

    // real input: a click gives the field the caret, typing fills it
    window.click(&desk, "text");
    window.type_text(&desk, "Tiếng Việt");
    wait_until("the typed text", || {
        window
            .element("text")
            .value()
            .is_some_and(|v| v.contains("Tiếng Việt"))
    });
}
