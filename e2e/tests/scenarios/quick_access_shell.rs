//! The hotkey parts of QA-09 and WS-06: a taken default uses the fallback, and switching the
//! feature off releases what was registered. The test holds the default hotkeys as "another
//! program"; nothing is injected with Win.

use e2e::{App, Desk, HeldHotkey, hold_hotkey, wait_until};
use tt_win::hotkeys::backquote_key;
use tt_win::input::Modifiers;

use crate::common::{SETTINGS, go_to, wait_name, wait_saved};
use crate::quick_access_support::fake_start;

const VK_SPACE: u16 = 0x20;

const fn held_with(ctrl: bool, shift: bool, win: bool) -> Modifiers {
    Modifiers {
        ctrl,
        alt: true,
        shift,
        win,
    }
}

const ALT: Modifiers = held_with(false, false, false);
const WIN_ALT: Modifiers = held_with(false, false, true);
const CTRL_ALT: Modifiers = held_with(true, false, false);
const WIN_ALT_SHIFT: Modifiers = held_with(false, true, true);
const CTRL_WIN_ALT: Modifiers = held_with(true, false, true);

/// Whether nobody holds the hotkey. It is released again at once.
fn free(modifiers: Modifiers, key: u16) -> bool {
    hold_hotkey(modifiers, key).is_some()
}

#[test]
#[ignore = "uses the real desktop"]
fn qa09_ws06_off_releases_and_a_taken_default_uses_the_fallback() {
    let Some(desk) = Desk::acquire("QA-09") else {
        return;
    };
    let backquote = backquote_key().expect("the key left of 1");
    // what the app will register instead, and the variants of the switcher's fallback
    let fallbacks = [
        (CTRL_ALT, VK_SPACE),
        (WIN_ALT, backquote),
        (WIN_ALT_SHIFT, backquote),
        (CTRL_WIN_ALT, backquote),
    ];
    if !fallbacks.iter().all(|(mods, key)| free(*mods, *key)) {
        desk.skip("a fallback hotkey is already taken");
        return;
    }
    let taken: [Option<HeldHotkey>; 2] = [hold_hotkey(ALT, VK_SPACE), hold_hotkey(ALT, backquote)];
    if taken.iter().any(Option::is_none) {
        desk.skip("a default hotkey is already taken");
        return;
    }

    let nothing = fake_start(std::path::Path::new("no-start-export"));
    let app = App::launch_with("QA-09", SETTINGS, nothing, |_| {});
    for (mods, key) in fallbacks {
        assert!(!free(mods, key), "a fallback or variant is not registered");
    }
    let window = app.open_settings();
    window.activate(&desk);
    go_to(&desk, &window, "nav-shortcuts", "shortcut-search");
    for action in ["open-quick-access", "open-window-switcher"] {
        wait_name(&window, &format!("shortcut-{action}-status"), "In use");
    }

    go_to(&desk, &window, "nav-quick-access", "quick-access-enabled");
    window.click(&desk, "quick-access-enabled");
    wait_saved(&app, "quick_access", "enabled", "false");
    wait_until("the Quick Access fallback released", || {
        free(CTRL_ALT, VK_SPACE)
    });
    go_to(&desk, &window, "nav-quick-switch", "switcher-enabled");
    window.click(&desk, "switcher-enabled");
    wait_saved(&app, "window_switcher", "enabled", "false");
    wait_until("the three switcher hotkeys released", || {
        fallbacks.iter().all(|(mods, key)| free(*mods, *key))
    });
}
