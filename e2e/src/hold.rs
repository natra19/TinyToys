//! The test as "another program" that owns a global hotkey.

use tt_win::hotkeys::{Hotkey, HotkeyError};
use tt_win::input::Modifiers;
use tt_win::system_window::SystemWindow;

/// A hotkey held by this test until dropped.
pub struct HeldHotkey {
    _hotkey: Hotkey,
    _window: SystemWindow,
}

/// `None` when someone else already owns `modifiers + virtual_key`.
pub fn hold_hotkey(modifiers: Modifiers, virtual_key: u16) -> Option<HeldHotkey> {
    let window = SystemWindow::new("tt-e2e-hold", |_| {}).expect("helper window");
    match window.register_hotkey(1, modifiers, virtual_key) {
        Ok(hotkey) => Some(HeldHotkey {
            _hotkey: hotkey,
            _window: window,
        }),
        Err(HotkeyError::Taken) => None,
        Err(error) => panic!("register: {error}"),
    }
}
