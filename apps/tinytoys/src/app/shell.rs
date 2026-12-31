//! Where the presses of shell hotkeys arrive. The popups and app window attach here.

use std::rc::Rc;

use super::App;
use crate::shell::{ShellAction, ShellPress};

/// What a shell hotkey press can drive; kept behind a trait so unit tests can drive the
/// exact dispatch rules through the fake hotkey registrar without opening real windows.
pub(crate) trait ShellTarget {
    fn cancel_switcher(&mut self);
    fn close_switcher(&mut self);
    fn close_quick_access(&mut self);
    fn toggle_quick_access(&mut self, at: std::time::Instant);
    fn press_switcher(&mut self, press: ShellPress);
    fn settings_is_front(&self) -> bool;
    fn open_settings_window(&mut self);
}

pub(crate) fn dispatch_shell(target: &mut impl ShellTarget, press: ShellPress) {
    match press.action {
        ShellAction::QuickAccess => {
            // back to the original window first, so that the popup returns there too
            target.cancel_switcher();
            target.toggle_quick_access(press.at);
        }
        ShellAction::WindowSwitcher => target.press_switcher(press),
        ShellAction::OpenWindow => {
            target.close_quick_access();
            target.close_switcher();
            if !target.settings_is_front() {
                target.open_settings_window();
            }
        }
    }
}

impl ShellTarget for &Rc<App> {
    fn cancel_switcher(&mut self) {
        App::cancel_switcher(self);
    }

    fn close_switcher(&mut self) {
        App::close_switcher(self);
    }

    fn close_quick_access(&mut self) {
        App::close_quick_access(self);
    }

    fn toggle_quick_access(&mut self, at: std::time::Instant) {
        App::toggle_quick_access(self, at);
    }

    fn press_switcher(&mut self, press: ShellPress) {
        App::press_switcher(self, press);
    }

    fn settings_is_front(&self) -> bool {
        App::settings_is_front(self)
    }

    fn open_settings_window(&mut self) {
        App::open_settings(self, None);
    }
}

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
        let mut target = self;
        dispatch_shell(&mut target, press);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;
    use crate::controller::Pressed;
    use crate::controller::tests::setup_with;
    use crate::registry::tests::Fault;

    #[derive(Default)]
    struct FakeShell {
        events: Vec<&'static str>,
        front: bool,
    }

    impl ShellTarget for FakeShell {
        fn cancel_switcher(&mut self) {
            self.events.push("cancel_switcher");
        }
        fn close_switcher(&mut self) {
            self.events.push("close_switcher");
        }
        fn close_quick_access(&mut self) {
            self.events.push("close_quick_access");
        }
        fn toggle_quick_access(&mut self, _at: Instant) {
            self.events.push("toggle_quick_access");
        }
        fn press_switcher(&mut self, _press: ShellPress) {
            self.events.push("press_switcher");
        }
        fn settings_is_front(&self) -> bool {
            self.front
        }
        fn open_settings_window(&mut self) {
            self.events.push("open_settings");
            self.front = true;
        }
    }

    #[test]
    fn open_tinytoys_hotkey_closes_popups_opens_window_and_ignores_when_front() {
        let mut setup = setup_with(Fault::None, &[]);
        let id = setup
            .system
            .id_of("Alt+Shift+Space")
            .expect("open-tinytoys registered");
        let Some(Pressed::Shell(press)) = setup.controller.hotkey_action(id, Instant::now()) else {
            panic!("expected shell press");
        };
        assert_eq!(press.action, ShellAction::OpenWindow);

        let mut fake = FakeShell::default();
        dispatch_shell(&mut fake, press);
        assert_eq!(
            fake.events,
            ["close_quick_access", "close_switcher", "open_settings"]
        );

        // Pressed again while already in front: nothing opened.
        fake.events.clear();
        dispatch_shell(&mut fake, press);
        assert_eq!(fake.events, ["close_quick_access", "close_switcher"]);

        // Minimized or behind another window: opens/brings to front again.
        fake.front = false;
        fake.events.clear();
        dispatch_shell(&mut fake, press);
        assert_eq!(
            fake.events,
            ["close_quick_access", "close_switcher", "open_settings"]
        );
    }
}
