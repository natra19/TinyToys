//! The shortcut editor's side: which action is recording and what went wrong.

use tt_core::{Hotkey, Key, Modifiers};

use super::Controller;
use crate::catalog::ACTIONS;
use crate::hotkeys::Registrar;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Recording {
    Idle,
    /// `held` shows the modifiers down so far; `hint` why the last keys were not accepted.
    Active {
        index: usize,
        held: Vec<&'static str>,
        hint: Option<String>,
        /// The key button has focus, so key presses are the new shortcut. Otherwise focus is
        /// on Clear, Reset or Cancel and keys do what they always do.
        capturing: bool,
    },
    /// The new shortcut was refused; the old one is kept.
    Refused {
        index: usize,
        message: String,
    },
}

impl<R: Registrar> Controller<R> {
    pub(crate) fn recording(&self) -> &Recording {
        &self.recording
    }

    pub(crate) fn is_recording(&self) -> bool {
        matches!(self.recording, Recording::Active { .. })
    }

    pub(crate) fn is_capturing(&self) -> bool {
        matches!(
            self.recording,
            Recording::Active {
                capturing: true,
                ..
            }
        )
    }

    pub(crate) fn set_capturing(&mut self, on: bool) {
        if let Recording::Active {
            capturing, held, ..
        } = &mut self.recording
        {
            *capturing = on;
            held.clear();
        }
    }

    /// A key was pressed that no hotkey can use.
    pub(crate) fn unsupported_key(&mut self) {
        if let Recording::Active { hint, .. } = &mut self.recording {
            *hint = Some("That key can't be used in a shortcut.".to_owned());
        }
    }

    /// Releases every hotkey so that the window receives them.
    pub(crate) fn start_recording(&mut self, index: usize) {
        self.hotkeys.pause();
        self.recording = Recording::Active {
            index,
            held: Vec::new(),
            hint: None,
            capturing: true,
        };
    }

    /// Also dismisses the message of a refused shortcut.
    pub(crate) fn cancel_recording(&mut self) {
        self.recording = Recording::Idle;
        self.hotkeys.resume();
    }

    /// A key went down or up while recording. `key` is `None` for modifiers and releases.
    pub(crate) fn key_input(&mut self, modifiers: Modifiers, key: Option<Key>) {
        let Recording::Active {
            index, held, hint, ..
        } = &mut self.recording
        else {
            return;
        };
        let index = *index;
        let Some(key) = key else {
            *held = modifier_names(modifiers);
            return;
        };
        match Hotkey::new(modifiers, key) {
            Err(error) => *hint = Some(format!("{}.", capitalised(&error.to_string()))),
            Ok(hotkey) => {
                self.cancel_recording();
                if let Err(message) = self.set_hotkey(index, Some(hotkey)) {
                    self.recording = Recording::Refused { index, message };
                }
            }
        }
    }

    pub(crate) fn clear_hotkey(&mut self, index: usize) {
        self.replace_hotkey(index, None);
    }

    pub(crate) fn reset_hotkey(&mut self, index: usize) {
        self.replace_hotkey(index, ACTIONS[index].default_hotkey());
    }

    fn replace_hotkey(&mut self, index: usize, hotkey: Option<Hotkey>) {
        self.cancel_recording();
        if let Err(message) = self.set_hotkey(index, hotkey) {
            self.recording = Recording::Refused { index, message };
        }
    }
}

pub(crate) fn modifier_names(modifiers: Modifiers) -> Vec<&'static str> {
    [
        (Modifiers::CTRL, "Ctrl"),
        (Modifiers::WIN, "Win"),
        (Modifiers::ALT, "Alt"),
        (Modifiers::SHIFT, "Shift"),
    ]
    .into_iter()
    .filter(|(modifier, _)| modifiers.contains(*modifier))
    .map(|(_, name)| name)
    .collect()
}

fn capitalised(text: &str) -> String {
    let mut characters = text.chars();
    characters
        .next()
        .map(|first| first.to_uppercase().chain(characters).collect())
        .unwrap_or_default()
}
