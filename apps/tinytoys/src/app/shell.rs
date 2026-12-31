//! Where the presses of shell hotkeys arrive. The popups attach here.

use std::rc::Rc;

use super::App;
use crate::shell::{ShellAction, ShellPress};

impl App {
    /// Runs outside any borrow of the controller.
    pub(crate) fn shell_pressed(self: &Rc<Self>, press: ShellPress) {
        tracing::debug!(
            action = press.action.id(),
            press = ?press.press,
            chord = %press.chord,
            waited = ?press.at.elapsed(),
            "shell hotkey"
        );
        match press.action {
            ShellAction::QuickAccess => self.quick_access_pressed(press),
            ShellAction::WindowSwitcher => self.window_switcher_pressed(press),
        }
    }

    fn quick_access_pressed(self: &Rc<Self>, press: ShellPress) {
        // back to the original window first, so that the popup returns there too
        self.cancel_switcher();
        self.toggle_quick_access(press.at);
    }

    fn window_switcher_pressed(self: &Rc<Self>, press: ShellPress) {
        self.press_switcher(press);
    }
}
