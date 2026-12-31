//! SC-E10: another program holds `Win+Shift+Z`; the fallback is registered and the page says
//! so. Nothing is pressed with the Win key, which this machine swallows.

use e2e::{App, Desk, hold_hotkey, wait_until};
use tt_win::input::Modifiers;

use crate::capture_support::assert_log_private;
use crate::color_picker_support::{Scene, assert_no_modifier};
use crate::common::{NO_SHELL_HOTKEYS, SETTINGS, go_to, wait_name};

const DEFAULT: Modifiers = Modifiers {
    ctrl: false,
    alt: false,
    shift: true,
    win: true,
};
const FALLBACK: Modifiers = Modifiers {
    ctrl: true,
    alt: true,
    shift: false,
    win: false,
};

#[test]
#[ignore = "uses the real desktop"]
fn sc_e10_hotkey_taken() {
    let Some(desk) = Desk::acquire("SC-E10") else {
        return;
    };
    if hold_hotkey(FALLBACK, u16::from(b'Z')).is_none() {
        desk.skip("another program holds the fallback Ctrl+Alt+Z");
        return;
    }
    // "another program"; if a real one already holds it, the case is the same
    let _held = hold_hotkey(DEFAULT, u16::from(b'Z'));
    // a window with a marker title in front while the app starts, so that SC-17 has
    // something it could find
    let scene = Scene::open();
    scene.front(&desk);
    let app = App::launch("SC-E10", &format!("{SETTINGS}{NO_SHELL_HOTKEYS}"));
    wait_until("the fallback to be registered", || {
        hold_hotkey(FALLBACK, u16::from(b'Z')).is_none()
    });

    // it stays on top of other windows and would cover the settings
    drop(scene);
    let window = app.open_settings();
    window.activate(&desk);
    go_to(
        &desk,
        &window,
        "nav-screen-capture",
        "shortcut-capture-screen-keys",
    );
    wait_name(
        &window,
        "shortcut-capture-screen-message",
        "Win+Shift+Z is in use. Using Ctrl+Alt+Z for now.",
    );
    assert_log_private(&app);
    assert_no_modifier();
}
