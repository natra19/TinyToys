//! Registers the hotkeys of running modules and of the app shell, and remembers how each
//! attempt went.

use tt_core::{Hotkey, HotkeyBinding, Modifiers};
use tt_win::capture_keys::CaptureKey;

use crate::shell::{Owner, Press};

/// Ids above this are reserved by Windows for shared libraries.
const LAST_ID: i32 = 0xBFFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegisterError {
    /// Windows or another program owns the combination.
    Taken,
    Other,
}

/// The system side of registration. Dropping a handle releases the hotkey.
pub(crate) trait Registrar {
    type Handle;
    /// The keyboard hook of the Windows capture keys; dropping it removes the hook.
    type Hook;
    /// With `repeats`, a held key is reported again and again.
    fn register(
        &mut self,
        id: i32,
        hotkey: Hotkey,
        repeats: bool,
    ) -> Result<Self::Handle, RegisterError>;

    /// The Print Screen key, alone or with Alt, which [`Hotkey`] cannot express.
    fn register_print_screen(&mut self, id: i32, alt: bool) -> Result<Self::Handle, RegisterError>;

    /// `None` when Windows refused the hook.
    fn hook_capture_keys(&mut self) -> Option<Self::Hook>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum HotkeyState {
    Active(Hotkey),
    /// The wanted hotkey is taken; `fallback` is registered instead.
    Fallback {
        wanted: Hotkey,
        fallback: Hotkey,
    },
    Taken(Hotkey),
    /// Another action of the app, named here, wants the same hotkey.
    Duplicate {
        wanted: Hotkey,
        other: &'static str,
    },
    NotSet,
}

/// What a registered hotkey stands for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Bound {
    pub(crate) owner: Owner,
    pub(crate) action: &'static str,
    pub(crate) press: Press,
    /// The forward hotkey of the action; the hotkey itself for [`Press::Forward`]. `None`
    /// for the Print Screen keys.
    pub(crate) chord: Option<Hotkey>,
}

struct Live<H> {
    id: i32,
    bound: Bound,
    _handle: H,
}

pub(crate) struct HotkeyManager<R: Registrar> {
    registrar: R,
    wanted: Vec<(Owner, Vec<HotkeyBinding>)>,
    live: Vec<Live<R::Handle>>,
    states: Vec<(&'static str, HotkeyState)>,
    /// The tool the Windows capture keys belong to, while it takes them.
    windows_keys: Option<Owner>,
    /// Kept across rebuilds, so that a held key is not seen as a new press.
    hook: Option<R::Hook>,
    paused: bool,
    last_id: i32,
}

impl<R: Registrar> HotkeyManager<R> {
    pub(crate) fn new(registrar: R) -> Self {
        Self {
            registrar,
            wanted: Vec::new(),
            live: Vec::new(),
            states: Vec::new(),
            windows_keys: None,
            hook: None,
            paused: false,
            last_id: 0,
        }
    }

    /// Replaces everything registered with what these owners want.
    pub(crate) fn apply(&mut self, wanted: Vec<(Owner, Vec<HotkeyBinding>)>) {
        self.wanted = wanted;
        if !self.paused {
            self.rebuild();
        }
    }

    /// Takes effect at the next [`Self::apply`].
    pub(crate) fn set_windows_keys(&mut self, owner: Option<Owner>) {
        self.windows_keys = owner;
    }

    /// What a capture key seen by the hook runs; `None` once the keys are given back.
    pub(crate) fn windows_key(&self, key: CaptureKey) -> Option<(Owner, &'static str)> {
        let owner = self.windows_keys.filter(|_| !self.paused)?;
        Some((owner, action_of(key)))
    }

    /// Releases every hotkey until [`Self::resume`], so that the shortcut editor can see them.
    pub(crate) fn pause(&mut self) {
        self.paused = true;
        self.live.clear();
        self.hook = None;
    }

    pub(crate) fn resume(&mut self) {
        if std::mem::take(&mut self.paused) {
            self.rebuild();
        }
    }

    pub(crate) fn release_all(&mut self) {
        self.wanted.clear();
        self.live.clear();
        self.states.clear();
        self.windows_keys = None;
        self.hook = None;
    }

    /// `None` when no running module or shell feature has the action.
    pub(crate) fn state(&self, action: &str) -> Option<HotkeyState> {
        self.states
            .iter()
            .find(|(known, _)| *known == action)
            .map(|(_, state)| *state)
    }

    /// The action behind a pressed hotkey.
    pub(crate) fn action_for(&self, id: i32) -> Option<Bound> {
        self.live
            .iter()
            .find(|live| live.id == id)
            .map(|live| live.bound)
    }

    /// Whether `hotkey` can be registered now. It is released again at once.
    pub(crate) fn probe(&mut self, hotkey: Hotkey) -> Result<(), RegisterError> {
        let id = self.next_id();
        self.registrar.register(id, hotkey, false).map(drop)
    }

    fn next_id(&mut self) -> i32 {
        self.last_id = self.last_id % LAST_ID + 1;
        self.last_id
    }

    /// Returns false when the system refused.
    fn register(&mut self, bound: Bound, hotkey: Hotkey) -> bool {
        let id = self.next_id();
        let repeats = matches!(bound.owner, Owner::Shell(action) if action.holds());
        match self.registrar.register(id, hotkey, repeats) {
            Ok(handle) => {
                self.live.push(Live {
                    id,
                    bound,
                    _handle: handle,
                });
                true
            }
            Err(error) => {
                tracing::info!(action = bound.action, press = ?bound.press, ?error, "hotkey not registered");
                false
            }
        }
    }

    fn register_forward(&mut self, owner: Owner, action: &'static str, hotkey: Hotkey) -> bool {
        let bound = Bound {
            owner,
            action,
            press: Press::Forward,
            chord: Some(hotkey),
        };
        self.register(bound, hotkey)
    }

    /// Preferred hotkeys first, then fallbacks, so that a fallback never takes a hotkey that
    /// another action asked for. The variants of hold mode come last.
    fn rebuild(&mut self) {
        self.live.clear();
        self.states.clear();
        let wanted = std::mem::take(&mut self.wanted);
        let mut refused = Vec::new();
        for (owner, bindings) in &wanted {
            for binding in bindings {
                let Some(hotkey) = binding.preferred else {
                    self.states.push((binding.action, HotkeyState::NotSet));
                    continue;
                };
                // of the actions that want the same hotkey, the first listed keeps it
                let first = wanted
                    .iter()
                    .flat_map(|(_, bindings)| bindings)
                    .find(|other| other.preferred == Some(hotkey));
                if let Some(first) = first.filter(|first| first.action != binding.action) {
                    let other = first.label;
                    let state = HotkeyState::Duplicate {
                        wanted: hotkey,
                        other,
                    };
                    self.states.push((binding.action, state));
                } else if self.register_forward(*owner, binding.action, hotkey) {
                    self.states
                        .push((binding.action, HotkeyState::Active(hotkey)));
                } else {
                    refused.push((*owner, binding.action, hotkey, binding.fallback));
                }
            }
        }
        for (owner, action, hotkey, fallback) in refused {
            let free = fallback.filter(|fallback| {
                !wanted
                    .iter()
                    .flat_map(|(_, bindings)| bindings)
                    .any(|binding| binding.preferred == Some(*fallback))
            });
            let state = match free {
                Some(fallback) if self.register_forward(owner, action, fallback) => {
                    HotkeyState::Fallback {
                        wanted: hotkey,
                        fallback,
                    }
                }
                _ => HotkeyState::Taken(hotkey),
            };
            self.states.push((action, state));
        }
        self.register_variants();
        self.take_windows_keys();
        self.wanted = wanted;
    }

    /// Shift (back) and Ctrl (pin) added to each registered hold-mode hotkey. One that is
    /// taken is left out: the rest still works.
    fn register_variants(&mut self) {
        let holding: Vec<Bound> = self
            .live
            .iter()
            .map(|live| live.bound)
            .filter(|bound| matches!(bound.owner, Owner::Shell(action) if action.holds()))
            .collect();
        for bound in holding {
            let Some(chord) = bound.chord else {
                continue;
            };
            for (press, added) in [
                (Press::Back, Modifiers::SHIFT),
                (Press::Pin, Modifiers::CTRL),
            ] {
                // a chord that has the modifier already has no such variant
                if chord.modifiers().contains(added) {
                    continue;
                }
                let modifiers = chord.modifiers() | added;
                if let Ok(hotkey) = Hotkey::new(modifiers, chord.key()) {
                    self.register(Bound { press, ..bound }, hotkey);
                }
            }
        }
    }

    /// The hook sees the keys first and keeps them from everyone. The Print Screen hotkeys are
    /// for where it sees nothing, over an elevated window; one that is refused is left out.
    fn take_windows_keys(&mut self) {
        let Some(owner) = self.windows_keys else {
            self.hook = None;
            return;
        };
        if self.hook.is_none() {
            self.hook = self.registrar.hook_capture_keys();
        }
        for (alt, key) in [(false, CaptureKey::Capture), (true, CaptureKey::Window)] {
            let id = self.next_id();
            match self.registrar.register_print_screen(id, alt) {
                Ok(handle) => {
                    let bound = Bound {
                        owner,
                        action: action_of(key),
                        press: Press::Forward,
                        chord: None,
                    };
                    self.live.push(Live {
                        id,
                        bound,
                        _handle: handle,
                    });
                }
                Err(error) => tracing::info!(alt, ?error, "Print Screen not registered"),
            }
        }
    }
}

fn action_of(key: CaptureKey) -> &'static str {
    match key {
        CaptureKey::Capture => screen_capture::CAPTURE,
        CaptureKey::Window => screen_capture::CAPTURE_WINDOW,
        CaptureKey::Record => screen_capture::RECORD,
    }
}

#[cfg(test)]
pub(crate) mod tests;
