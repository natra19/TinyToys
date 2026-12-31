//! What the user can do, independent of any window: tools on and off, shortcuts, preferences.

use std::time::{Duration, Instant};

use tt_core::settings::{General, Theme, WindowSwitcher};
use tt_core::{Hotkey, HotkeyBinding, ModuleId, Settings, SystemEvent};
use tt_win::capture_keys::CaptureKey;

use crate::catalog::{ACTIONS, shell_bindings};
use crate::host::{HostQueue, Request};
use crate::hotkeys::{HotkeyManager, HotkeyState, RegisterError, Registrar};
use crate::prefs::Prefs;
use crate::registry::Registry;
use crate::shell::{Owner, ShellAction, ShellPress};
use crate::system::StartupRegistration;

/// The hook and the Print Screen hotkey both report a press only if Windows let it through the
/// hook after all; the second report would cancel what the first began.
const SAME_PRESS: Duration = Duration::from_millis(300);

mod recording;
mod rows;

pub(crate) use recording::Recording;
pub(crate) use rows::{Row, RowState};

/// What a pressed hotkey asks for.
pub(crate) enum Pressed {
    /// Run by [`Controller::run_action`].
    Tool(ModuleId, &'static str),
    Shell(ShellPress),
}

/// One-time per-run prompt asking whether TinyToys should take the Windows capture keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum WindowsKeysPrompt {
    /// Not yet shown in this run.
    #[default]
    Ready,
    /// Open in the main window.
    Open,
    /// Already shown or answered in this run.
    Done,
}

pub(crate) struct Controller<R: Registrar> {
    pub(crate) prefs: Prefs,
    pub(crate) registry: Registry,
    hotkeys: HotkeyManager<R>,
    startup: Box<dyn StartupRegistration>,
    startup_error: Option<String>,
    recording: Recording,
    search: String,
    /// The capture key action last run, and when.
    last_capture_key: Option<(&'static str, Instant)>,
    attention_only: bool,
    windows_keys_prompt: WindowsKeysPrompt,
    /// Keeps what modules can ask about up to date.
    publish: Box<dyn Fn(&General)>,
}

impl<R: Registrar> Controller<R> {
    pub(crate) fn new(
        prefs: Prefs,
        registry: Registry,
        hotkeys: HotkeyManager<R>,
        startup: Box<dyn StartupRegistration>,
    ) -> Self {
        Self {
            prefs,
            registry,
            hotkeys,
            startup,
            startup_error: None,
            recording: Recording::Idle,
            search: String::new(),
            last_capture_key: None,
            attention_only: false,
            windows_keys_prompt: WindowsKeysPrompt::Ready,
            publish: Box::new(|_| {}),
        }
    }

    pub(crate) fn publish_to(&mut self, publish: impl Fn(&General) + 'static) {
        self.publish = Box::new(publish);
    }

    pub(crate) fn settings(&self) -> &Settings {
        self.prefs.settings()
    }

    /// Starts and stops modules as the settings say, then registers their hotkeys.
    pub(crate) fn sync(&mut self) {
        (self.publish)(&self.prefs.settings().general);
        self.registry.sync(self.prefs.settings());
        self.refresh_hotkeys();
        // the editor of a tool that was switched off is disabled
        if let Recording::Active { index, .. } = self.recording
            && !ACTIONS[index].enabled(self.settings())
        {
            self.cancel_recording();
        }
        let capture = &self.prefs.settings().screen_capture;
        if self.windows_keys_prompt == WindowsKeysPrompt::Open
            && (capture.windows_keys_asked || !capture.enabled)
        {
            self.windows_keys_prompt = WindowsKeysPrompt::Done;
        }
    }

    pub(crate) fn ask_windows_keys(&self) -> bool {
        self.windows_keys_prompt == WindowsKeysPrompt::Open
    }

    /// Opens the one-time Windows capture keys prompt when Screen Capture is on and unanswered.
    pub(crate) fn settings_window_opened(&mut self) {
        let capture = &self.prefs.settings().screen_capture;
        if self.windows_keys_prompt == WindowsKeysPrompt::Ready
            && capture.enabled
            && !capture.windows_keys_asked
            && !capture.use_windows_keys
        {
            self.windows_keys_prompt = WindowsKeysPrompt::Open;
        }
    }

    /// Closing the window without answering leaves the setting unanswered for the next run,
    /// while ensuring the prompt is not shown again during this run.
    pub(crate) fn settings_window_closed(&mut self) {
        if self.windows_keys_prompt == WindowsKeysPrompt::Open {
            self.windows_keys_prompt = WindowsKeysPrompt::Done;
        }
    }

    /// Saves the user's yes or no answer so the prompt is never shown again.
    pub(crate) fn answer_windows_keys(&mut self, use_keys: bool) {
        self.windows_keys_prompt = WindowsKeysPrompt::Done;
        self.edit(|settings| {
            settings.screen_capture.use_windows_keys = use_keys;
            settings.screen_capture.windows_keys_asked = true;
        });
    }

    /// Closes the prompt without saving an answer (e.g. Esc); asks again at the next run.
    pub(crate) fn dismiss_windows_keys_prompt(&mut self) {
        if self.windows_keys_prompt == WindowsKeysPrompt::Open {
            self.windows_keys_prompt = WindowsKeysPrompt::Done;
        }
    }

    pub(crate) fn set_enabled(&mut self, module: ModuleId, enabled: bool) {
        self.prefs
            .update(|settings| settings.set_enabled(module, enabled));
        if enabled {
            self.registry.retry(module);
        }
        self.sync();
    }

    pub(crate) fn set_shell_enabled(&mut self, action: ShellAction, enabled: bool) {
        self.edit(|settings| match action {
            ShellAction::QuickAccess => settings.quick_access.enabled = enabled,
            ShellAction::WindowSwitcher => settings.window_switcher.enabled = enabled,
            ShellAction::OpenWindow => {}
        });
    }

    /// Any other change to the settings: saved, told to the modules, hotkeys registered again.
    pub(crate) fn edit(&mut self, change: impl FnOnce(&mut Settings)) {
        self.prefs.update(change);
        (self.publish)(&self.prefs.settings().general);
        self.registry.settings_changed(self.prefs.settings());
        self.sync();
    }

    /// `at` is when Windows delivered the press.
    pub(crate) fn hotkey_action(&mut self, id: i32, at: Instant) -> Option<Pressed> {
        let bound = self.hotkeys.action_for(id)?;
        if bound.chord.is_none() && !self.first_report(bound.action, at) {
            return None;
        }
        Some(match bound.owner {
            Owner::Tool(module) => Pressed::Tool(module, bound.action),
            Owner::Shell(action) => Pressed::Shell(ShellPress {
                action,
                press: bound.press,
                chord: bound.chord?,
                at,
            }),
        })
    }

    /// The hotkey that runs `action` now: the chosen one, or the fallback that stands in.
    pub(crate) fn registered(&self, action: &str) -> Option<Hotkey> {
        match self.hotkeys.state(action)? {
            HotkeyState::Active(hotkey) => Some(hotkey),
            HotkeyState::Fallback { fallback, .. } => Some(fallback),
            HotkeyState::Taken(_) | HotkeyState::Duplicate { .. } | HotkeyState::NotSet => None,
        }
    }

    /// What a Windows capture key asks for, as the keyboard hook saw it.
    pub(crate) fn capture_key_action(&mut self, key: CaptureKey, at: Instant) -> Option<Pressed> {
        let (owner, action) = self.hotkeys.windows_key(key)?;
        match owner {
            Owner::Tool(module) if self.first_report(action, at) => {
                Some(Pressed::Tool(module, action))
            }
            _ => None,
        }
    }

    fn first_report(&mut self, action: &'static str, at: Instant) -> bool {
        let repeated = self.last_capture_key.is_some_and(|(last, then)| {
            last == action && at.saturating_duration_since(then) < SAME_PRESS
        });
        self.last_capture_key = Some((action, at));
        !repeated
    }

    pub(crate) fn run_action(&mut self, module: ModuleId, action: &str) {
        self.registry.on_action(module, action);
        self.release_failed();
    }

    /// Releases the hotkeys of a module that failed during the last call; true if one did.
    pub(crate) fn release_failed(&mut self) -> bool {
        let failed = self.registry.take_failed();
        if failed {
            self.refresh_hotkeys();
        }
        failed
    }

    pub(crate) fn module_failed(&mut self, module: ModuleId) {
        self.registry.report_failure(module);
        self.release_failed();
    }

    pub(crate) fn system_event(&mut self, event: SystemEvent) {
        self.registry.system_event(event);
        self.release_failed();
    }

    pub(crate) fn set_theme(&mut self, theme: Theme) {
        self.edit(|settings| settings.general.theme = theme);
    }

    pub(crate) fn set_play_sounds(&mut self, on: bool) {
        self.edit(|settings| settings.general.play_sounds = on);
    }

    pub(crate) fn set_start_with_windows(&mut self, on: bool) {
        match self.startup.set(on) {
            Ok(()) => {
                self.startup_error = None;
                self.edit(|settings| settings.general.start_with_windows = on);
            }
            Err(error) => self.startup_error = Some(error.to_string()),
        }
    }

    /// Makes the switch show what Windows will really do, where Windows can tell.
    pub(crate) fn refresh_startup(&mut self) {
        if let Some(on) = self.startup.state()
            && on != self.settings().general.start_with_windows
        {
            self.startup_error = None;
            self.edit(|settings| settings.general.start_with_windows = on);
        }
    }

    pub(crate) fn startup_error(&self) -> Option<&str> {
        self.startup_error.as_deref()
    }

    /// Every setting and shortcut back to its default.
    pub(crate) fn reset_all(&mut self) {
        self.cancel_recording();
        if self.settings().general.start_with_windows {
            self.set_start_with_windows(false);
        }
        self.edit(Settings::reset);
        // a policy may have kept it on
        if let Some(on) = self.startup.state() {
            self.edit(|settings| settings.general.start_with_windows = on);
        }
    }

    /// Changes one shortcut, or says why not and keeps the old one.
    pub(crate) fn set_hotkey(
        &mut self,
        index: usize,
        hotkey: Option<Hotkey>,
    ) -> Result<(), String> {
        let action = &ACTIONS[index];
        if let Some(hotkey) = hotkey.filter(|new| (action.get)(self.settings()) != Some(*new)) {
            let switcher = action.owner == Owner::Shell(ShellAction::WindowSwitcher);
            if switcher && WindowSwitcher::refuses(hotkey) {
                return Err(WindowSwitcher::SHIFT_REFUSED.to_owned());
            }
            let holder = ACTIONS.iter().find(|other| {
                other.id != action.id && (other.get)(self.settings()) == Some(hotkey)
            });
            if let Some(other) = holder {
                let tool = other.owner.name();
                return Err(format!(
                    "{hotkey} is used by {tool}: {}. Choose another.",
                    other.label
                ));
            }
            // our own hotkeys are released while probing, so only others can hold it
            self.hotkeys.pause();
            let free = self.hotkeys.probe(hotkey);
            self.hotkeys.resume();
            match free {
                Ok(()) => {}
                Err(RegisterError::Taken) => {
                    return Err(format!("{hotkey} is in use. Choose another."));
                }
                Err(RegisterError::Other) => {
                    return Err(format!("Windows refused {hotkey}. Choose another."));
                }
            }
        }
        self.edit(|settings| (action.set)(settings, hotkey));
        Ok(())
    }

    pub(crate) fn set_search(&mut self, text: &str) {
        self.search = text.to_owned();
    }

    pub(crate) fn search(&self) -> &str {
        &self.search
    }

    pub(crate) fn set_attention_only(&mut self, on: bool) {
        self.attention_only = on;
    }

    pub(crate) fn attention_only(&self) -> bool {
        self.attention_only
    }

    /// Stops the modules, releases the hotkeys and saves. The event loop is about to end, so
    /// the settings edits still in `queued` (a module makes them as it stops) are applied here.
    pub(crate) fn shutdown(&mut self, queued: &HostQueue) {
        self.registry.stop_all();
        while let Some(request) = queued.next() {
            if let Request::EditSettings(edit) = request {
                self.prefs.update(edit);
            }
        }
        self.hotkeys.release_all();
        self.prefs.save();
    }

    fn refresh_hotkeys(&mut self) {
        let wanted = self.wanted_hotkeys();
        self.hotkeys.apply(wanted);
        // asking for bindings can fail a module too
        if self.registry.take_failed() {
            let wanted = self.wanted_hotkeys();
            self.hotkeys.apply(wanted);
        }
    }

    /// The tools first: of two actions that want one hotkey, the first keeps it.
    fn wanted_hotkeys(&mut self) -> Vec<(Owner, Vec<HotkeyBinding>)> {
        let settings = self.prefs.settings();
        let tools = self.registry.bindings(settings);
        // only while the module runs: it gives no bindings otherwise
        let capture = settings.screen_capture.use_windows_keys
            && tools
                .iter()
                .any(|(module, _)| *module == ModuleId::ScreenCapture);
        self.hotkeys
            .set_windows_keys(capture.then_some(Owner::Tool(ModuleId::ScreenCapture)));
        tools
            .into_iter()
            .map(|(module, bindings)| (Owner::Tool(module), bindings))
            .chain(shell_bindings(settings))
            .collect()
    }
}

#[cfg(test)]
pub(crate) mod tests;
