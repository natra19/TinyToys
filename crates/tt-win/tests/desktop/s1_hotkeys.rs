use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use tt_win::hotkeys::HotkeyError;
use tt_win::input::Modifiers;
use tt_win::system_window::{SystemEvent, SystemWindow};
use tt_win::test_support::{EditKind, TestWindow, WindowOptions, chord, pump_until};

use crate::common::{desktop, report};

const fn mods(ctrl: bool, alt: bool, shift: bool, win: bool) -> Modifiers {
    Modifiers {
        ctrl,
        alt,
        shift,
        win,
    }
}

const WIN_SHIFT: Modifiers = mods(false, false, true, true);
const ALT: Modifiers = mods(false, true, false, false);
const ALT_SHIFT: Modifiers = mods(false, true, true, false);
const CTRL_ALT: Modifiers = mods(true, true, false, false);

const DEFAULTS: [(&str, Modifiers, u8); 16] = [
    ("Alt+Space (Quick Access)", ALT, 0x20),
    ("Alt+Shift+V (popup)", ALT_SHIFT, b'V'),
    ("Ctrl+Alt+V (popup fallback)", CTRL_ALT, b'V'),
    ("Alt+Shift+P (plain text)", ALT_SHIFT, b'P'),
    ("Alt+Shift+C (append copy)", ALT_SHIFT, b'C'),
    ("Alt+Shift+X (copy without breaks)", ALT_SHIFT, b'X'),
    ("Alt+Shift+T (always on top)", ALT_SHIFT, b'T'),
    ("Ctrl+Alt+T (on top fallback)", CTRL_ALT, b'T'),
    ("Win+Shift+X (color picker)", WIN_SHIFT, b'X'),
    ("Ctrl+Alt+X (picker fallback)", CTRL_ALT, b'X'),
    ("Alt+Shift+N (new note)", ALT_SHIFT, b'N'),
    ("Alt+Shift+B (clipboard note)", ALT_SHIFT, b'B'),
    ("Alt+Shift+H (hide/show notes)", ALT_SHIFT, b'H'),
    ("Alt+Shift+M (Performance)", ALT_SHIFT, b'M'),
    // Controls without the Win key prove delivery of the event.
    (
        "Ctrl+Alt+Shift+F24 (control)",
        mods(true, true, true, false),
        0x87,
    ),
    (
        "Ctrl+Alt+F9 (control)",
        mods(true, true, false, false),
        0x78,
    ),
];

#[test]
#[ignore = "uses the real desktop"]
fn s1_default_hotkeys_register_and_fire() {
    let Some(desktop) = desktop() else { return };
    let fired = Rc::new(RefCell::new(Vec::new()));
    let log = fired.clone();
    let system = SystemWindow::new("tt-test-s1", move |event| {
        if let SystemEvent::Hotkey(id) = event {
            log.borrow_mut().push(id);
        }
    })
    .expect("system window");
    let other = SystemWindow::new("tt-test-s1-other", |_| {}).expect("second window");
    let window = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let mut failures = Vec::new();
    let mut win_registered = 0;
    for (index, (name, modifiers, key)) in DEFAULTS.into_iter().enumerate() {
        let id = index as i32 + 1;
        let _hotkey = match system.register_hotkey(id, modifiers, u16::from(key)) {
            Ok(hotkey) => hotkey,
            Err(error) => {
                report(&format!("S1 {name}: not registered: {error}"));
                if !modifiers.win {
                    failures.push(name);
                }
                continue;
            }
        };
        win_registered += usize::from(modifiers.win);
        let second = other.register_hotkey(id, modifiers, u16::from(key));
        assert!(
            matches!(second, Err(HotkeyError::Taken)),
            "{name}: expected Taken"
        );
        assert!(window.focus(), "test window not in front");
        let target = window.target().expect("target");
        chord(&desktop.session, &target, modifiers, u16::from(key)).expect("send");
        let seen = pump_until(Duration::from_secs(2), || fired.borrow().contains(&id));
        match (seen, modifiers.win) {
            (true, _) => report(&format!("S1 {name}: registered, fired")),
            // Something on a machine may swallow the injected Win key.
            (false, true) => report(&format!("S1 {name}: registered, firing NOT VERIFIED")),
            (false, false) => failures.push(name),
        }
    }
    assert!(
        failures.is_empty(),
        "controls did not register or fire: {failures:?}"
    );
    assert!(win_registered > 0, "no default hotkey registered at all");
}
