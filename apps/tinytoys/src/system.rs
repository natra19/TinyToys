//! The real side of the traits: Windows hotkeys and start-with-Windows.

use std::path::Path;
use std::rc::Rc;

use tt_core::{Hotkey, Modifiers};
use tt_win::autostart::Autostart;
use tt_win::hotkeys::HotkeyError;
use tt_win::package::startup_task::{self, State};
use tt_win::system_window::SystemWindow;

use crate::hotkeys::{RegisterError, Registrar};

/// The name a hotkey uses for the key left of 1, whose virtual key depends on the layout.
const BACKQUOTE: &str = "`";
/// `VK_SNAPSHOT`, the Print Screen key.
const PRINT_SCREEN: u16 = 0x2C;

pub(crate) struct SystemRegistrar {
    pub(crate) window: Rc<SystemWindow>,
}

impl Registrar for SystemRegistrar {
    type Handle = tt_win::hotkeys::Hotkey;
    type Hook = tt_win::capture_keys::CaptureKeys;

    fn register(
        &mut self,
        id: i32,
        hotkey: Hotkey,
        repeats: bool,
    ) -> Result<Self::Handle, RegisterError> {
        let held = hotkey.modifiers();
        let modifiers = tt_win::input::Modifiers {
            ctrl: held.contains(Modifiers::CTRL),
            alt: held.contains(Modifiers::ALT),
            shift: held.contains(Modifiers::SHIFT),
            win: held.contains(Modifiers::WIN),
        };
        let key = if hotkey.key().name() == BACKQUOTE {
            // a layout without that key: shown as in use, so that the user records another
            tt_win::hotkeys::backquote_key().ok_or(RegisterError::Taken)?
        } else {
            hotkey.virtual_key()
        };
        let registered = if repeats {
            self.window.register_repeating_hotkey(id, modifiers, key)
        } else {
            self.window.register_hotkey(id, modifiers, key)
        };
        registered.map_err(refused)
    }

    fn register_print_screen(&mut self, id: i32, alt: bool) -> Result<Self::Handle, RegisterError> {
        let modifiers = tt_win::input::Modifiers {
            alt,
            ..Default::default()
        };
        self.window
            .register_hotkey(id, modifiers, PRINT_SCREEN)
            .map_err(refused)
    }

    fn hook_capture_keys(&mut self) -> Option<Self::Hook> {
        self.window
            .hook_capture_keys()
            .map_err(|error| tracing::warn!(%error, "the capture keys stay with Windows"))
            .ok()
    }
}

fn refused(error: HotkeyError) -> RegisterError {
    match error {
        HotkeyError::Taken => RegisterError::Taken,
        HotkeyError::Os(_) => RegisterError::Other,
    }
}

/// Puts the app in, or takes it out of, the list Windows starts at sign-in.
pub(crate) trait StartupRegistration {
    fn set(&self, enabled: bool) -> Result<(), StartupError>;

    /// Whether Windows will start the app; `None` where the saved setting is all there is.
    fn state(&self) -> Option<bool> {
        None
    }
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum StartupError {
    #[error("Starting with Windows is not available with a custom data folder.")]
    Unavailable,
    #[error("Windows didn't accept the change to the startup entry.")]
    Failed,
    #[error(
        "Windows has startup turned off for TinyToys. Turn it on in Settings > Apps > Startup."
    )]
    DisabledByUser,
    #[error("Your organization has turned off starting TinyToys with Windows.")]
    DisabledByPolicy,
    #[error("Your organization starts TinyToys with Windows. It can't be turned off here.")]
    EnabledByPolicy,
}

/// The id of the startup task in the package manifest.
const TASK_ID: &str = "TinyToysStartup";

/// The startup task of the MSIX package.
pub(crate) struct StartupTaskEntry;

impl StartupRegistration for StartupTaskEntry {
    fn set(&self, enabled: bool) -> Result<(), StartupError> {
        let result = if enabled {
            startup_task::enable(TASK_ID)
        } else {
            startup_task::disable(TASK_ID)
        };
        let state = result.map_err(|error| {
            tracing::error!(%error, "startup task not changed");
            StartupError::Failed
        })?;
        outcome(enabled, state)
    }

    fn state(&self) -> Option<bool> {
        startup_task::state(TASK_ID)
            .map_err(|error| tracing::warn!(%error, "startup task not read"))
            .ok()
            .map(starts)
    }
}

fn starts(state: State) -> bool {
    matches!(state, State::Enabled | State::EnabledByPolicy)
}

/// Whether the state Windows ended in is what was asked for, and if not, why.
fn outcome(wanted: bool, state: State) -> Result<(), StartupError> {
    match (wanted, state) {
        (true, State::Enabled | State::EnabledByPolicy) => Ok(()),
        (true, State::DisabledByUser) => Err(StartupError::DisabledByUser),
        (true, State::DisabledByPolicy) => Err(StartupError::DisabledByPolicy),
        (false, State::EnabledByPolicy) => Err(StartupError::EnabledByPolicy),
        (false, State::Disabled | State::DisabledByUser | State::DisabledByPolicy) => Ok(()),
        (true, State::Disabled) | (false, State::Enabled) => Err(StartupError::Failed),
    }
}

/// For runs with their own data folder (tests): the user's Run key is left alone.
pub(crate) struct NoStartup;

impl StartupRegistration for NoStartup {
    fn set(&self, _: bool) -> Result<(), StartupError> {
        Err(StartupError::Unavailable)
    }
}

/// Windows starts the app with this at sign-in: no window opens then.
pub(crate) const STARTUP_ARGUMENT: &str = "--startup";

/// The value `TinyToys` of the per-user Run key, pointing at this executable.
pub(crate) struct RunKey(pub(crate) Autostart);

impl RunKey {
    /// Adds [`STARTUP_ARGUMENT`] to an entry written by a version that did not know it.
    pub(crate) fn make_silent(&self) {
        if let Ok(Some(command)) = self.0.get()
            && let Some(command) = silent(&command)
            && let Err(error) = self.0.set(&command)
        {
            tracing::warn!(%error, "startup entry not updated");
        }
    }
}

/// The entry with the argument, when it is only a quoted path as earlier versions wrote it.
fn silent(command: &str) -> Option<String> {
    let path = command.strip_prefix('"')?.strip_suffix('"')?;
    (!path.is_empty() && !path.contains('"')).then(|| format!("{command} {STARTUP_ARGUMENT}"))
}

impl StartupRegistration for RunKey {
    fn set(&self, enabled: bool) -> Result<(), StartupError> {
        let result = if enabled {
            let exe = std::env::current_exe().map_err(|error| {
                tracing::error!(%error, "own path unknown");
                StartupError::Failed
            })?;
            self.0.set(&command_line(&exe))
        } else {
            self.0.remove()
        };
        result.map_err(|error| {
            tracing::error!(%error, "startup entry not changed");
            StartupError::Failed
        })
    }
}

/// Quoted, because the path may contain spaces.
fn command_line(exe: &Path) -> String {
    format!("\"{}\" {STARTUP_ARGUMENT}", exe.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turning_startup_on_succeeds_only_when_windows_will_start_the_app() {
        assert!(outcome(true, State::Enabled).is_ok());
        assert!(outcome(true, State::EnabledByPolicy).is_ok());
        assert!(matches!(
            outcome(true, State::DisabledByUser),
            Err(StartupError::DisabledByUser)
        ));
        assert!(matches!(
            outcome(true, State::DisabledByPolicy),
            Err(StartupError::DisabledByPolicy)
        ));
        assert!(matches!(
            outcome(true, State::Disabled),
            Err(StartupError::Failed)
        ));
    }

    #[test]
    fn turning_startup_off_fails_under_a_policy_that_keeps_it_on() {
        assert!(outcome(false, State::Disabled).is_ok());
        assert!(outcome(false, State::DisabledByUser).is_ok());
        assert!(matches!(
            outcome(false, State::EnabledByPolicy),
            Err(StartupError::EnabledByPolicy)
        ));
        assert!(matches!(
            outcome(false, State::Enabled),
            Err(StartupError::Failed)
        ));
    }

    #[test]
    fn the_startup_command_is_the_quoted_path_and_asks_for_no_window() {
        let path = Path::new(r"C:\Program Files\TinyToys\tinytoys.exe");
        assert_eq!(
            command_line(path),
            r#""C:\Program Files\TinyToys\tinytoys.exe" --startup"#
        );
    }

    #[test]
    fn only_an_entry_of_an_earlier_version_is_completed() {
        let old = r#""C:\Program Files\TinyToys\tinytoys.exe""#;
        let new = command_line(Path::new(r"C:\Program Files\TinyToys\tinytoys.exe"));
        assert_eq!(silent(old).as_deref(), Some(new.as_str()));
        assert_eq!(silent(&new), None);
        assert_eq!(silent(r#""C:\a.exe" "b""#), None);
        assert_eq!(silent(""), None);
    }
}
