//! The loaded settings and the automatic saving of every change.

use std::time::SystemTime;

use tt_core::{Settings, SettingsStore, SettingsWarning};

const NOT_SAVED: &str = "Couldn't save your settings. Changes apply until you quit.";
const UNREADABLE: &str = "The settings file couldn't be read, so changes aren't saved.";

pub(crate) struct Prefs {
    store: SettingsStore,
    settings: Settings,
    /// The file could not be read: saving would destroy it.
    save_blocked: bool,
    error: Option<&'static str>,
}

impl Prefs {
    pub(crate) fn load(store: SettingsStore, now: SystemTime) -> (Self, Vec<SettingsWarning>) {
        let (settings, warnings, save_blocked) = match store.load(now) {
            Ok(loaded) => (loaded.settings, loaded.warnings, false),
            Err(error) => {
                tracing::error!(%error, "settings not loaded");
                (Settings::default(), Vec::new(), true)
            }
        };
        let prefs = Self {
            store,
            settings,
            save_blocked,
            error: save_blocked.then_some(UNREADABLE),
        };
        (prefs, warnings)
    }

    pub(crate) fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The message to show while the last save did not work.
    pub(crate) fn error(&self) -> Option<&'static str> {
        self.error
    }

    pub(crate) fn update(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.save();
    }

    pub(crate) fn save(&mut self) {
        if self.save_blocked {
            return;
        }
        self.error = match self.store.save(&self.settings) {
            Ok(()) => None,
            Err(error) => {
                tracing::error!(%error, "settings not saved");
                Some(NOT_SAVED)
            }
        };
    }
}
