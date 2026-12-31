use std::cell::RefCell;
use std::rc::Rc;

use tt_core::ModuleId;

use super::*;
use crate::shell::ShellAction;
use tt_win::capture_keys::CaptureKey;

/// Which hotkeys are registered now, and which belong to "another program".
#[derive(Default)]
pub(crate) struct System {
    pub(crate) taken: Vec<Hotkey>,
    pub(crate) held: Vec<(i32, Hotkey)>,
    /// Ids registered to report a held key again and again.
    repeating: Vec<i32>,
    /// Ids that hold the Print Screen key now, alone or with Alt.
    pub(crate) print_screen: Vec<(i32, bool)>,
    pub(crate) print_screen_taken: bool,
    /// Keyboard hooks installed now, and how many there ever were.
    pub(crate) hooks: usize,
    pub(crate) hooked: usize,
}

#[derive(Clone, Default)]
pub(crate) struct Fake(pub(crate) Rc<RefCell<System>>);

pub(crate) struct Handle {
    id: i32,
    system: Fake,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.system
            .0
            .borrow_mut()
            .held
            .retain(|(id, _)| *id != self.id);
        self.system
            .0
            .borrow_mut()
            .print_screen
            .retain(|(id, _)| *id != self.id);
    }
}

impl Registrar for Fake {
    type Handle = Handle;

    fn register(
        &mut self,
        id: i32,
        hotkey: Hotkey,
        repeats: bool,
    ) -> Result<Handle, RegisterError> {
        let mut system = self.0.borrow_mut();
        let used = system.taken.contains(&hotkey) || system.held.iter().any(|(_, h)| *h == hotkey);
        if used {
            return Err(RegisterError::Taken);
        }
        system.held.push((id, hotkey));
        if repeats {
            system.repeating.push(id);
        }
        Ok(Handle {
            id,
            system: self.clone(),
        })
    }

    type Hook = Hook;

    fn register_print_screen(&mut self, id: i32, alt: bool) -> Result<Handle, RegisterError> {
        let mut system = self.0.borrow_mut();
        if system.print_screen_taken || system.print_screen.iter().any(|(_, a)| *a == alt) {
            return Err(RegisterError::Taken);
        }
        system.print_screen.push((id, alt));
        Ok(Handle {
            id,
            system: self.clone(),
        })
    }

    fn hook_capture_keys(&mut self) -> Option<Hook> {
        let mut system = self.0.borrow_mut();
        system.hooks += 1;
        system.hooked += 1;
        Some(Hook(self.clone()))
    }
}

pub(crate) struct Hook(Fake);

impl Drop for Hook {
    fn drop(&mut self) {
        self.0.0.borrow_mut().hooks -= 1;
    }
}

impl Fake {
    pub(crate) fn print_screen_held(&self) -> usize {
        self.0.borrow().print_screen.len()
    }

    pub(crate) fn hooks(&self) -> usize {
        self.0.borrow().hooks
    }

    pub(crate) fn held(&self) -> Vec<String> {
        let mut held: Vec<String> = self
            .0
            .borrow()
            .held
            .iter()
            .map(|(_, hotkey)| hotkey.to_string())
            .collect();
        held.sort();
        held
    }

    pub(crate) fn repeating(&self) -> Vec<String> {
        let system = self.0.borrow();
        let mut held: Vec<String> = system
            .held
            .iter()
            .filter(|(id, _)| system.repeating.contains(id))
            .map(|(_, hotkey)| hotkey.to_string())
            .collect();
        held.sort();
        held
    }

    /// The id of the registration of `text`.
    pub(crate) fn id_of(&self, text: &str) -> Option<i32> {
        let wanted = hotkey(text);
        let system = self.0.borrow();
        let found = system.held.iter().find(|(_, held)| *held == wanted);
        found.map(|(id, _)| *id)
    }

    pub(crate) fn take(&self, text: &str) {
        self.0.borrow_mut().taken.push(hotkey(text));
    }
}

pub(crate) fn hotkey(text: &str) -> Hotkey {
    text.parse().expect("valid hotkey")
}

fn binding(action: &'static str, label: &'static str, text: &str) -> HotkeyBinding {
    HotkeyBinding::new(action, label, Some(hotkey(text)))
}

fn manager() -> (Fake, HotkeyManager<Fake>) {
    let system = Fake::default();
    (system.clone(), HotkeyManager::new(system))
}

#[test]
fn registers_and_finds_the_action_of_a_press() {
    let (system, mut manager) = manager();
    let none = HotkeyBinding::new("json", "JSON", None);
    let bindings = vec![binding("popup", "Popup", "Win+Shift+V"), none];
    manager.apply(vec![(Owner::Tool(ModuleId::AdvancedCopy), bindings)]);

    let id = system.0.borrow().held[0].0;
    let bound = manager.action_for(id).expect("live");
    assert_eq!(
        (bound.owner, bound.action, bound.press),
        (Owner::Tool(ModuleId::AdvancedCopy), "popup", Press::Forward)
    );
    assert_eq!(manager.state("json"), Some(HotkeyState::NotSet));
    assert_eq!(manager.state("unknown"), None);
}

#[test]
fn a_duplicate_names_the_first_action_and_is_not_registered() {
    let (system, mut manager) = manager();
    manager.apply(vec![
        (
            Owner::Tool(ModuleId::AdvancedCopy),
            vec![binding("popup", "Popup", "Win+Shift+V")],
        ),
        (
            Owner::Tool(ModuleId::ColorPicker),
            vec![binding("pick", "Pick", "Win+Shift+V")],
        ),
    ]);
    assert_eq!(system.held(), ["Win+Shift+V"]);
    let expected = HotkeyState::Duplicate {
        wanted: hotkey("Win+Shift+V"),
        other: "Popup",
    };
    assert_eq!(manager.state("pick"), Some(expected));
}

#[test]
fn the_fallback_serves_a_taken_default_only_when_nobody_wants_it() {
    let (system, mut manager) = manager();
    system.take("Win+Shift+V");
    let mut popup = binding("popup", "Popup", "Win+Shift+V");
    popup.fallback = Some(hotkey("Ctrl+Alt+V"));
    manager.apply(vec![(
        Owner::Tool(ModuleId::AdvancedCopy),
        vec![popup.clone()],
    )]);
    assert_eq!(
        system.held(),
        ["Alt+Ctrl+V".parse::<Hotkey>().expect("valid").to_string()]
    );
    assert!(matches!(
        manager.state("popup"),
        Some(HotkeyState::Fallback { .. })
    ));

    let other = binding("other", "Other", "Ctrl+Alt+V");
    manager.apply(vec![(
        Owner::Tool(ModuleId::AdvancedCopy),
        vec![popup, other],
    )]);
    assert_eq!(
        manager.state("popup"),
        Some(HotkeyState::Taken(hotkey("Win+Shift+V")))
    );
    assert_eq!(
        manager.state("other"),
        Some(HotkeyState::Active(hotkey("Ctrl+Alt+V")))
    );
}

#[test]
fn a_taken_choice_without_fallback_stays_unregistered() {
    let (system, mut manager) = manager();
    system.take("Ctrl+Alt+A");
    manager.apply(vec![(
        Owner::Tool(ModuleId::Awake),
        vec![binding("a", "A", "Ctrl+Alt+A")],
    )]);
    assert!(system.held().is_empty());
    assert_eq!(
        manager.state("a"),
        Some(HotkeyState::Taken(hotkey("Ctrl+Alt+A")))
    );
}

#[test]
fn pausing_releases_and_resuming_restores_the_latest_bindings() {
    let (system, mut manager) = manager();
    manager.apply(vec![(
        Owner::Tool(ModuleId::Awake),
        vec![binding("a", "A", "Ctrl+Alt+A")],
    )]);
    manager.pause();
    assert!(system.held().is_empty());
    manager.apply(vec![(
        Owner::Tool(ModuleId::Awake),
        vec![binding("a", "A", "Ctrl+Alt+B")],
    )]);
    assert!(
        system.held().is_empty(),
        "nothing registers while recording"
    );
    manager.resume();
    assert_eq!(system.held(), ["Ctrl+Alt+B"]);
    manager.release_all();
    assert!(system.held().is_empty());
}

#[test]
fn probing_leaves_nothing_registered() {
    let (system, mut manager) = manager();
    system.take("Ctrl+Alt+A");
    assert_eq!(
        manager.probe(hotkey("Ctrl+Alt+A")),
        Err(RegisterError::Taken)
    );
    assert_eq!(manager.probe(hotkey("Ctrl+Alt+B")), Ok(()));
    assert!(system.held().is_empty());
}

const SWITCHER: Owner = Owner::Shell(ShellAction::WindowSwitcher);

fn switcher(text: &str) -> (Owner, Vec<HotkeyBinding>) {
    let mut binding = binding("switcher", "Switcher", text);
    binding.fallback = Some(hotkey("Win+Alt+F9"));
    (SWITCHER, vec![binding])
}

#[test]
fn hold_mode_registers_the_chord_with_shift_and_ctrl_and_only_it_repeats() {
    let (system, mut manager) = manager();
    let popup = Owner::Shell(ShellAction::QuickAccess);
    manager.apply(vec![
        (popup, vec![binding("popup", "Popup", "Ctrl+Alt+Q")]),
        switcher("Alt+F8"),
    ]);
    assert_eq!(
        system.held(),
        ["Alt+F8", "Alt+Shift+F8", "Ctrl+Alt+F8", "Ctrl+Alt+Q"]
    );
    assert_eq!(
        system.repeating(),
        ["Alt+F8", "Alt+Shift+F8", "Ctrl+Alt+F8"]
    );
    for (text, press) in [
        ("Alt+F8", Press::Forward),
        ("Alt+Shift+F8", Press::Back),
        ("Ctrl+Alt+F8", Press::Pin),
    ] {
        let id = system.id_of(text).expect("registered");
        let expected = Bound {
            owner: SWITCHER,
            action: "switcher",
            press,
            chord: Some(hotkey("Alt+F8")),
        };
        assert_eq!(manager.action_for(id), Some(expected), "{text}");
    }
    manager.pause();
    assert!(system.held().is_empty());
}

#[test]
fn a_taken_variant_is_left_out_and_the_variants_follow_the_fallback() {
    let (system, mut manager) = manager();
    system.take("Alt+Shift+F8");
    manager.apply(vec![switcher("Alt+F8")]);
    assert_eq!(system.held(), ["Alt+F8", "Ctrl+Alt+F8"]);
    assert_eq!(
        manager.state("switcher"),
        Some(HotkeyState::Active(hotkey("Alt+F8")))
    );

    system.take("Alt+F8");
    manager.apply(vec![switcher("Alt+F8")]);
    assert_eq!(
        system.held(),
        ["Ctrl+Win+Alt+F9", "Win+Alt+F9", "Win+Alt+Shift+F9"]
    );
}

#[test]
fn a_chord_with_ctrl_has_no_pin_variant() {
    let (system, mut manager) = manager();
    manager.apply(vec![switcher("Ctrl+Alt+F8")]);
    assert_eq!(system.held(), ["Ctrl+Alt+F8", "Ctrl+Alt+Shift+F8"]);
}

#[test]
fn a_variant_never_takes_a_hotkey_that_an_action_asked_for() {
    let (system, mut manager) = manager();
    let tool = (
        Owner::Tool(ModuleId::Awake),
        vec![binding("a", "A", "Ctrl+Alt+F8")],
    );
    manager.apply(vec![tool, switcher("Alt+F8")]);
    let id = system.id_of("Ctrl+Alt+F8").expect("registered");
    assert_eq!(manager.action_for(id).map(|bound| bound.action), Some("a"));
}

const CAPTURE: Owner = Owner::Tool(ModuleId::ScreenCapture);

#[test]
fn the_capture_keys_are_taken_only_while_wanted() {
    let (system, mut manager) = manager();
    manager.apply(Vec::new());
    assert_eq!((system.hooks(), system.print_screen_held()), (0, 0));
    assert_eq!(manager.windows_key(CaptureKey::Capture), None);

    manager.set_windows_keys(Some(CAPTURE));
    manager.apply(Vec::new());
    assert_eq!((system.hooks(), system.print_screen_held()), (1, 2));
    assert_eq!(
        manager.windows_key(CaptureKey::Record),
        Some((CAPTURE, screen_capture::RECORD))
    );
    let registered = system.0.borrow().print_screen.clone();
    for (id, alt) in registered {
        let bound = manager.action_for(id).expect("bound");
        let wanted = if alt {
            screen_capture::CAPTURE_WINDOW
        } else {
            screen_capture::CAPTURE
        };
        assert_eq!((bound.owner, bound.action), (CAPTURE, wanted));
    }
    // another change of the settings keeps the hook
    manager.apply(Vec::new());
    assert_eq!(system.0.borrow().hooked, 1);

    // the shortcut editor gets the keys meanwhile
    manager.pause();
    assert_eq!((system.hooks(), system.print_screen_held()), (0, 0));
    assert_eq!(manager.windows_key(CaptureKey::Capture), None);
    manager.resume();
    assert_eq!((system.hooks(), system.print_screen_held()), (1, 2));

    manager.set_windows_keys(None);
    manager.apply(Vec::new());
    assert_eq!((system.hooks(), system.print_screen_held()), (0, 0));

    manager.set_windows_keys(Some(CAPTURE));
    manager.apply(Vec::new());
    manager.release_all();
    assert_eq!((system.hooks(), system.print_screen_held()), (0, 0));
}

#[test]
fn a_print_screen_owned_by_another_program_still_leaves_the_hook() {
    let (system, mut manager) = manager();
    system.0.borrow_mut().print_screen_taken = true;
    manager.set_windows_keys(Some(CAPTURE));
    manager.apply(Vec::new());
    assert_eq!((system.hooks(), system.print_screen_held()), (1, 0));
}
