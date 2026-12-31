//! HK-01: the default shortcuts can be registered on this PC. Each is registered and released
//! at once; nothing is pressed.

use e2e::{Desk, hold_hotkey};
use tt_win::input::Modifiers;

const fn mods(ctrl: bool, alt: bool, shift: bool, win: bool) -> Modifiers {
    Modifiers {
        ctrl,
        alt,
        shift,
        win,
    }
}

const ALT: Modifiers = mods(false, true, false, false);
const ALT_SHIFT: Modifiers = mods(false, true, true, false);
const WIN_SHIFT: Modifiers = mods(false, false, true, true);

#[test]
#[ignore = "uses the real desktop"]
fn hk01_the_default_shortcuts_are_free() {
    let Some(_desk) = Desk::acquire("HK-01") else {
        return;
    };
    let mut defaults = vec![
        ("Alt+Space".to_owned(), ALT, 0x20),
        ("Win+Shift+X".to_owned(), WIN_SHIFT, u16::from(b'X')),
        ("Win+Shift+Z".to_owned(), WIN_SHIFT, u16::from(b'Z')),
        ("Win+Shift+E".to_owned(), WIN_SHIFT, u16::from(b'E')),
        (
            "Ctrl+Alt+Shift+D".to_owned(),
            mods(true, true, true, false),
            u16::from(b'D'),
        ),
    ];
    for key in "VPCXTNBHMOE".bytes() {
        let name = format!("Alt+Shift+{}", char::from(key));
        defaults.push((name, ALT_SHIFT, u16::from(key)));
    }
    let taken: Vec<String> = defaults
        .into_iter()
        .filter(|(_, modifiers, key)| hold_hotkey(*modifiers, *key).is_none())
        .map(|(name, ..)| name)
        .collect();
    assert!(
        taken.is_empty(),
        "held by Windows or another program (a running TinyToys?): {taken:?}"
    );
}
