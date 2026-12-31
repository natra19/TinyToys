use std::rc::Rc;
use std::time::SystemTime;

use tempfile::TempDir;
use tt_core::{Key, Modifiers, SettingsStore};

use super::*;
use crate::host::HostQueue;
use crate::hotkeys::tests::{Fake as System, hotkey};
use crate::registry::tests::{Fake, Fault, Log, paths};
use crate::shell::{Press, ShellAction};
use crate::system::{NoStartup, StartupError, StartupRegistration};
use tt_win::capture_keys::CaptureKey;

pub(crate) struct Setup {
    pub(crate) controller: Controller<System>,
    pub(crate) system: System,
    pub(crate) log: Log,
    pub(crate) folder: TempDir,
}

impl Setup {
    fn saved(&self) -> String {
        std::fs::read_to_string(self.folder.path().join("settings.toml")).unwrap_or_default()
    }
}

pub(crate) fn setup_with(fault_of_awake: Fault, taken: &[&str]) -> Setup {
    let folder = TempDir::new().expect("temp folder");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    let (prefs, _) = Prefs::load(store, SystemTime::UNIX_EPOCH);
    let log = Log::default();
    let modules = TOOLS
        .into_iter()
        .map(|id| {
            let fault = if id == ModuleId::Awake {
                fault_of_awake
            } else {
                Fault::None
            };
            Fake::boxed(id, fault, &log)
        })
        .collect();
    let registry = Registry::new(modules, Rc::new(HostQueue::new(|| {})), paths());
    let system = System::default();
    for text in taken {
        system.take(text);
    }
    let hotkeys = HotkeyManager::new(system.clone());
    let mut controller = Controller::new(prefs, registry, hotkeys, Box::new(NoStartup));
    controller.sync();
    Setup {
        controller,
        system,
        log,
        folder,
    }
}

fn setup() -> Setup {
    setup_with(Fault::None, &[])
}

use crate::catalog::{TOOLS, index_of};

fn index(id: &str) -> usize {
    index_of(id).expect("known action")
}

const CTRL_ALT: Modifiers = Modifiers::CTRL;

fn key(name: &str) -> Option<Key> {
    Key::from_name(name)
}

#[test]
fn switching_a_tool_off_releases_its_hotkeys_and_saves() {
    let mut setup = setup();
    let before = setup.system.held().len();
    setup.controller.set_enabled(ModuleId::DeskNotes, false);
    assert_eq!(setup.system.held().len(), before - 3);
    assert_eq!(setup.controller.row(index("new-note")).status, "Tool off");
    assert_eq!(
        setup.controller.tool_status(ModuleId::DeskNotes),
        "Off. Shortcuts released."
    );
    assert!(setup.saved().contains("enabled = false"));
}

#[test]
fn recording_releases_everything_then_saves_the_new_shortcut() {
    let mut setup = setup();
    setup.controller.start_recording(index("paste-plain"));
    assert!(setup.system.held().is_empty());
    let modifiers = CTRL_ALT | Modifiers::ALT;
    setup.controller.key_input(modifiers, None);
    assert_eq!(
        setup.controller.row(index("paste-plain")).keys,
        ["Ctrl", "Alt"]
    );
    setup.controller.key_input(modifiers, key("K"));
    assert_eq!(*setup.controller.recording(), Recording::Idle);
    assert!(setup.system.held().contains(&"Ctrl+Alt+K".to_owned()));
    assert!(setup.saved().contains("plain_text_hotkey = \"Ctrl+Alt+K\""));
}

#[test]
fn a_key_without_modifier_keeps_recording_with_a_hint() {
    let mut setup = setup();
    setup.controller.start_recording(index("paste-plain"));
    setup.controller.key_input(Modifiers::NONE, key("K"));
    let row = setup.controller.row(index("paste-plain"));
    assert_eq!(row.state, RowState::Recording);
    assert_eq!(row.error, "A hotkey needs at least one modifier.");
    setup.controller.cancel_recording();
    assert!(!setup.system.held().is_empty());
}

#[test]
fn a_taken_or_duplicate_shortcut_is_refused_and_the_old_one_kept() {
    let mut setup = setup_with(Fault::None, &["Ctrl+K"]);
    let plain = index("paste-plain");
    let old = setup.controller.row(plain).keys;

    setup.controller.start_recording(plain);
    setup.controller.key_input(Modifiers::CTRL, key("K"));
    let row = setup.controller.row(plain);
    assert_eq!(row.error, "Ctrl+K is in use. Choose another.");
    assert_eq!(row.keys, old);

    let taken = setup
        .controller
        .set_hotkey(plain, Some(hotkey("Win+Shift+X")));
    assert_eq!(
        taken,
        Err("Win+Shift+X is used by Color Picker: Pick a color. Choose another.".to_owned())
    );
}

#[test]
fn clear_and_reset_change_only_that_shortcut() {
    let mut setup = setup();
    let plain = index("paste-plain");
    setup.controller.clear_hotkey(plain);
    assert_eq!(setup.controller.row(plain).status, "Not set");
    setup.controller.reset_hotkey(plain);
    assert_eq!(setup.controller.row(plain).status, "OK");
}

#[test]
fn a_taken_default_shows_the_fallback_and_asks_for_attention() {
    let setup = setup_with(Fault::None, &["Alt+Shift+V"]);
    let popup = setup.controller.row(index("paste-popup"));
    assert_eq!((popup.status, popup.state), ("In use", RowState::Error));
    assert_eq!(
        popup.error,
        "Alt+Shift+V is in use. Using Ctrl+Alt+V for now."
    );
    assert_eq!(
        setup.controller.main_keys(ModuleId::AdvancedCopy).0,
        ["Ctrl", "Alt", "V"]
    );
    let (text, tool) = setup.controller.attention().expect("attention");
    assert!(text.starts_with("Open paste menu: Alt+Shift+V is in use."));
    assert_eq!(tool, 2);
}

#[test]
fn a_panicking_tool_releases_its_hotkeys_and_is_reported() {
    let mut setup = setup_with(Fault::PanicsOnAction, &[]);
    setup
        .controller
        .set_hotkey(index("awake-toggle"), Some(hotkey("Ctrl+Alt+W")))
        .expect("free");
    setup.controller.run_action(ModuleId::Awake, "awake-toggle");
    assert!(!setup.system.held().contains(&"Ctrl+Alt+W".to_owned()));
    assert_eq!(
        setup.controller.tool_status(ModuleId::Awake),
        "Stopped after an error"
    );
    let (text, _) = setup.controller.attention().expect("attention");
    assert_eq!(text, "Awake stopped after an error.");
}

#[test]
fn search_ignores_case_and_the_filter_keeps_problems_only() {
    let mut setup = setup_with(Fault::None, &["Alt+Shift+T", "Ctrl+Alt+T"]);
    setup.controller.set_search("PICK");
    assert!(setup.controller.row(index("pick-color")).shown);
    assert!(!setup.controller.row(index("new-note")).shown);
    setup.controller.set_search("");
    setup.controller.set_attention_only(true);
    assert!(setup.controller.row(index("pin-toggle")).shown);
    assert!(!setup.controller.row(index("pick-color")).shown);
}

#[test]
fn reset_restores_every_default() {
    let mut setup = setup();
    setup.controller.set_enabled(ModuleId::Awake, false);
    setup.controller.set_theme(Theme::Dark);
    setup.controller.reset_all();
    assert_eq!(setup.controller.settings().general.theme, Theme::System);
    assert!(setup.controller.settings().is_enabled(ModuleId::Awake));
}

#[test]
fn start_with_windows_reports_that_it_is_unavailable() {
    let mut setup = setup();
    setup.controller.set_start_with_windows(true);
    assert!(!setup.controller.settings().general.start_with_windows);
    assert!(setup.controller.startup_error().is_some());
}

/// Windows keeps the entry on, whatever is asked.
struct LockedOn;

impl StartupRegistration for LockedOn {
    fn set(&self, _: bool) -> Result<(), StartupError> {
        Err(StartupError::EnabledByPolicy)
    }

    fn state(&self) -> Option<bool> {
        Some(true)
    }
}

#[test]
fn the_startup_switch_shows_what_windows_says() {
    let mut setup = setup();
    setup.controller.startup = Box::new(LockedOn);
    setup.controller.refresh_startup();
    assert!(setup.controller.settings().general.start_with_windows);
    setup.controller.reset_all();
    assert!(setup.controller.settings().general.start_with_windows);
    assert!(setup.controller.startup_error().is_some());
}

#[test]
fn a_failed_save_is_shown_until_one_works() {
    let mut setup = setup();
    let file = setup.folder.path().join("settings.toml");
    let _ = std::fs::remove_file(&file);
    std::fs::create_dir(&file).expect("a folder in the way");
    setup.controller.set_play_sounds(false);
    assert!(setup.controller.prefs.error().is_some());
    std::fs::remove_dir(&file).expect("removed");
    setup.controller.set_play_sounds(true);
    assert!(setup.controller.prefs.error().is_none());
}

#[test]
fn quitting_stops_modules_and_releases_hotkeys() {
    let mut setup = setup();
    setup.controller.shutdown(&HostQueue::new(|| {}));
    assert!(setup.system.held().is_empty());
    let stops = setup
        .log
        .borrow()
        .iter()
        .filter(|line| line.ends_with("stop"))
        .count();
    assert_eq!(stops, TOOLS.len());
}

#[test]
fn a_hotkey_that_does_not_work_is_not_shown_as_keys() {
    let setup = setup_with(Fault::None, &["Alt+Shift+T", "Ctrl+Alt+T"]);
    let shown = setup.controller.main_keys(ModuleId::AlwaysOnTop);
    assert_eq!(shown, (Vec::new(), "In use"));
}

#[test]
fn switching_the_tool_off_ends_the_recording_of_its_shortcut() {
    let mut setup = setup();
    setup.controller.start_recording(index("new-note"));
    setup.controller.set_enabled(ModuleId::DeskNotes, false);
    assert_eq!(*setup.controller.recording(), Recording::Idle);
    assert!(!setup.system.held().is_empty());
}

#[test]
fn keys_are_recorded_only_while_the_key_button_has_focus() {
    let mut setup = setup();
    setup.controller.start_recording(index("new-note"));
    assert!(setup.controller.is_capturing());
    setup.controller.set_capturing(false);
    assert!(setup.controller.is_recording() && !setup.controller.is_capturing());
}

#[test]
fn an_unsupported_key_says_so() {
    let mut setup = setup();
    setup.controller.start_recording(index("new-note"));
    setup.controller.unsupported_key();
    let row = setup.controller.row(index("new-note"));
    assert_eq!(row.error, "That key can't be used in a shortcut.");
}

#[test]
fn a_reported_failure_releases_the_hotkeys_of_that_tool() {
    let mut setup = setup();
    let before = setup.system.held().len();
    setup.controller.module_failed(ModuleId::DeskNotes);
    assert_eq!(setup.system.held().len(), before - 3);
    assert_eq!(setup.controller.row(index("new-note")).status, "Tool off");
    setup.controller.set_enabled(ModuleId::DeskNotes, true);
    assert_eq!(setup.system.held().len(), before);
}

/// A module that remembers something as it stops, over the queue the app uses.
fn remembering() -> (Controller<System>, Rc<HostQueue>, TempDir) {
    let folder = TempDir::new().expect("temp folder");
    let store = SettingsStore::new(folder.path().join("settings.toml"));
    let (prefs, _) = Prefs::load(store, SystemTime::UNIX_EPOCH);
    let host = Rc::new(HostQueue::new(|| {}));
    let module = Fake::boxed(ModuleId::Converter, Fault::EditsOnStop, &Log::default());
    let registry = Registry::new(vec![module], host.clone(), paths());
    let hotkeys = HotkeyManager::new(System::default());
    let mut controller = Controller::new(prefs, registry, hotkeys, Box::new(NoStartup));
    controller.sync();
    (controller, host, folder)
}

fn remembered(folder: &TempDir) -> bool {
    std::fs::read_to_string(folder.path().join("settings.toml"))
        .is_ok_and(|saved| saved.contains("last_tab = \"time\""))
}

/// Quit from the tray and the end of the Windows session both end in `shutdown`, after which
/// no queued request is ever handled.
#[test]
fn what_a_module_saves_as_it_stops_survives_the_quit() {
    let (mut controller, host, folder) = remembering();
    assert!(!remembered(&folder));
    controller.shutdown(&host);
    assert!(remembered(&folder));
}

/// The app is still running: the request is handled from the event loop, as in `App::drain`.
#[test]
fn what_a_module_saves_as_it_is_switched_off_is_written() {
    let (mut controller, host, folder) = remembering();
    controller.set_enabled(ModuleId::Converter, false);
    while let Some(request) = host.next() {
        if let crate::host::Request::EditSettings(edit) = request {
            controller.edit(edit);
        }
    }
    assert!(remembered(&folder));
    assert!(!controller.settings().converter.enabled);
}

#[test]
fn a_shell_feature_releases_its_hotkeys_while_off() {
    let mut setup = setup();
    let before = setup.system.held().len();
    setup
        .controller
        .set_shell_enabled(ShellAction::WindowSwitcher, false);
    assert_eq!(setup.system.held().len(), before - 3);
    let row = setup.controller.row(index("open-window-switcher"));
    assert_eq!(row.status, "Tool off");
    setup
        .controller
        .set_shell_enabled(ShellAction::QuickAccess, false);
    assert_eq!(setup.system.held().len(), before - 4);
    assert!(setup.saved().contains("[quick_access]"));
}

#[test]
fn a_shell_press_carries_its_kind_and_the_registered_chord() {
    let mut setup = setup_with(Fault::None, &["Alt+`"]);
    let id = setup.system.id_of("Win+Alt+Shift+`").expect("registered");
    let at = std::time::Instant::now();
    let Some(Pressed::Shell(press)) = setup.controller.hotkey_action(id, at) else {
        panic!("not a shell press");
    };
    assert_eq!(
        (press.action, press.press, press.chord, press.at),
        (
            ShellAction::WindowSwitcher,
            Press::Back,
            hotkey("Win+Alt+`"),
            at
        )
    );
    let row = setup.controller.row(index("open-window-switcher"));
    assert_eq!(row.error, "Alt+` is in use. Using Win+Alt+` for now.");
    assert_eq!(row.status, "In use");
    let (text, page) = setup.controller.attention().expect("attention");
    assert!(text.starts_with("Open Quick Switch: Alt+`"), "{text}");
    assert_eq!(page, TOOLS.len() + 1);
}

#[test]
fn the_switcher_refuses_a_shortcut_with_shift_and_quick_access_does_not() {
    let mut setup = setup();
    let switcher = index("open-window-switcher");
    setup.controller.start_recording(switcher);
    setup
        .controller
        .key_input(Modifiers::ALT | Modifiers::SHIFT, key("K"));
    let row = setup.controller.row(switcher);
    assert_eq!(
        row.error,
        "Shift moves back, so the shortcut can't include Shift."
    );
    assert_eq!(row.keys, ["Alt", "`"]);

    let popup = index("open-quick-access");
    let chosen = hotkey("Alt+Shift+K");
    assert_eq!(setup.controller.set_hotkey(popup, Some(chosen)), Ok(()));
}

#[test]
fn a_tool_shortcut_of_the_shell_is_refused_by_name() {
    let mut setup = setup();
    let plain = index("paste-plain");
    let taken = setup
        .controller
        .set_hotkey(plain, Some(hotkey("Alt+Space")))
        .expect_err("used");
    assert_eq!(
        taken,
        "Alt+Space is used by Quick Access: Open Quick Access. Choose another."
    );
}

fn use_windows_keys(controller: &mut Controller<System>, on: bool) {
    controller.edit(|settings| settings.screen_capture.use_windows_keys = on);
}

#[test]
fn the_capture_keys_follow_the_switch_the_tool_and_quit() {
    let mut setup = setup();
    assert_eq!(
        (setup.system.hooks(), setup.system.print_screen_held()),
        (0, 0),
        "off by default until the user turns it on"
    );

    use_windows_keys(&mut setup.controller, true);
    assert_eq!(setup.system.hooks(), 1);
    assert_eq!(setup.system.print_screen_held(), 2);

    let start = std::time::Instant::now();
    let later = |ms| start + std::time::Duration::from_millis(ms);
    let pressed = setup
        .controller
        .capture_key_action(CaptureKey::Window, start);
    assert!(matches!(
        pressed,
        Some(Pressed::Tool(ModuleId::ScreenCapture, "capture-window"))
    ));
    // the hotkey reporting the same press does nothing more
    let id = setup.system.0.borrow().print_screen[1].0;
    assert!(setup.controller.hotkey_action(id, later(20)).is_none());
    assert!(setup.controller.hotkey_action(id, later(900)).is_some());

    setup.controller.set_enabled(ModuleId::ScreenCapture, false);
    assert_eq!(
        (setup.system.hooks(), setup.system.print_screen_held()),
        (0, 0)
    );
    assert!(
        setup
            .controller
            .capture_key_action(CaptureKey::Capture, later(2000))
            .is_none()
    );
    setup.controller.set_enabled(ModuleId::ScreenCapture, true);
    assert_eq!(setup.system.hooks(), 1);

    // while a shortcut is recorded the keys are Windows'
    setup.controller.start_recording(index("paste-plain"));
    assert_eq!(setup.system.hooks(), 0);
    setup.controller.cancel_recording();
    assert_eq!(setup.system.hooks(), 1);

    use_windows_keys(&mut setup.controller, false);
    assert_eq!(
        (setup.system.hooks(), setup.system.print_screen_held()),
        (0, 0)
    );
}

#[test]
fn alt_space_and_alt_shift_letters_can_be_recorded() {
    let mut setup = setup();
    let plain = index("paste-plain");
    for (modifiers, key) in [
        (Modifiers::ALT | Modifiers::SHIFT, "K"),
        (Modifiers::ALT, "F9"),
    ] {
        setup.controller.start_recording(plain);
        setup.controller.key_input(modifiers, Key::from_name(key));
        assert!(!setup.controller.is_recording());
        assert!(
            setup
                .controller
                .settings()
                .advanced_copy
                .plain_text_hotkey
                .is_some()
        );
    }
    setup.controller.clear_hotkey(index("open-quick-access"));
    setup.controller.start_recording(plain);
    setup
        .controller
        .key_input(Modifiers::ALT, Key::from_name("Space"));
    assert_eq!(
        setup.controller.settings().advanced_copy.plain_text_hotkey,
        Some(hotkey("Alt+Space"))
    );
}

#[test]
fn open_tinytoys_hotkey_fallback_conflict_clear_and_overview_keys() {
    // Default registers Alt+Shift+Space.
    let mut setup = setup();
    assert_eq!(
        setup.controller.registered("open-tinytoys"),
        Some(hotkey("Alt+Shift+Space"))
    );
    assert_eq!(
        setup.controller.open_window_keys(),
        (vec!["Alt", "Shift", "Space"], "")
    );

    // Clearing is kept and clears Overview keys to Not set.
    let open = index("open-tinytoys");
    setup.controller.clear_hotkey(open);
    assert_eq!(setup.controller.registered("open-tinytoys"), None);
    assert_eq!(setup.controller.open_window_keys(), (Vec::new(), "Not set"));
    assert!(setup.saved().contains("open_hotkey = \"\""));
    setup.controller.reset_hotkey(open);
    assert_eq!(
        setup.controller.open_window_keys(),
        (vec!["Alt", "Shift", "Space"], "")
    );

    // Conflict with a tool: recording a tool onto Alt+Shift+Space names TinyToys.
    let plain = index("paste-plain");
    let err = setup
        .controller
        .set_hotkey(plain, Some(hotkey("Alt+Shift+Space")))
        .expect_err("used by TinyToys");
    assert_eq!(
        err,
        "Alt+Shift+Space is used by TinyToys: Open TinyToys. Choose another."
    );

    // If a settings file gives both a tool and Open TinyToys the same hotkey, the tool keeps it.
    setup.controller.edit(|settings| {
        settings.awake.toggle_hotkey = Some(hotkey("Alt+Shift+Space"));
    });
    assert_eq!(
        setup.controller.registered("awake-toggle"),
        Some(hotkey("Alt+Shift+Space"))
    );
    assert_eq!(setup.controller.registered("open-tinytoys"), None);
    assert_eq!(setup.controller.open_window_keys(), (Vec::new(), "In use"));
    assert_eq!(setup.controller.row(open).status, "In use");

    // Taken default uses fallback Ctrl+Alt+Shift+Space, and Overview reflects the fallback.
    let taken = setup_with(Fault::None, &["Alt+Shift+Space"]);
    assert_eq!(
        taken.controller.registered("open-tinytoys"),
        Some(hotkey("Ctrl+Alt+Shift+Space"))
    );
    assert_eq!(
        taken.controller.open_window_keys(),
        (vec!["Ctrl", "Alt", "Shift", "Space"], "")
    );
    let (msg, page) = taken.controller.attention().expect("attention");
    assert!(msg.starts_with("Open TinyToys: Alt+Shift+Space"), "{msg}");
    assert_eq!(page, TOOLS.len() + 2);

    // Both default and fallback taken: unregistered, Overview shows In use.
    let both = setup_with(Fault::None, &["Alt+Shift+Space", "Ctrl+Alt+Shift+Space"]);
    assert_eq!(both.controller.registered("open-tinytoys"), None);
    assert_eq!(both.controller.open_window_keys(), (Vec::new(), "In use"));
}

fn setup_in(folder: &std::path::Path) -> (Controller<System>, System) {
    let store = SettingsStore::new(folder.join("settings.toml"));
    let (prefs, _) = Prefs::load(store, SystemTime::UNIX_EPOCH);
    let log = Log::default();
    let modules = TOOLS
        .into_iter()
        .map(|id| Fake::boxed(id, Fault::None, &log))
        .collect();
    let registry = Registry::new(modules, Rc::new(HostQueue::new(|| {})), paths());
    let system = System::default();
    let hotkeys = HotkeyManager::new(system.clone());
    let mut controller = Controller::new(prefs, registry, hotkeys, Box::new(NoStartup));
    controller.sync();
    (controller, system)
}

#[test]
fn windows_keys_prompt_asks_once_and_saves_yes_or_no() {
    // Silent start (window never opened): asks nothing and takes no Windows keys.
    let mut yes_setup = setup();
    assert!(!yes_setup.controller.ask_windows_keys());
    assert_eq!(
        (
            yes_setup.system.hooks(),
            yes_setup.system.print_screen_held()
        ),
        (0, 0)
    );

    // Opening the main window opens the prompt; keys are still untouched until answered.
    yes_setup.controller.settings_window_opened();
    assert!(yes_setup.controller.ask_windows_keys());
    assert_eq!(yes_setup.system.hooks(), 0);

    // Answering yes turns the setting on, installs the hook and saves the answer.
    yes_setup.controller.answer_windows_keys(true);
    assert!(!yes_setup.controller.ask_windows_keys());
    assert!(
        yes_setup
            .controller
            .settings()
            .screen_capture
            .use_windows_keys
    );
    assert!(
        yes_setup
            .controller
            .settings()
            .screen_capture
            .windows_keys_asked
    );
    assert_eq!(
        (
            yes_setup.system.hooks(),
            yes_setup.system.print_screen_held()
        ),
        (1, 2)
    );
    yes_setup.controller.settings_window_closed();
    yes_setup.controller.settings_window_opened();
    assert!(!yes_setup.controller.ask_windows_keys());

    // Next run keeps yes and never asks again.
    let (mut next, next_sys) = setup_in(yes_setup.folder.path());
    assert_eq!((next_sys.hooks(), next_sys.print_screen_held()), (1, 2));
    next.settings_window_opened();
    assert!(!next.ask_windows_keys());

    // Reset keeps the answer key and turns the Windows keys off.
    next.reset_all();
    assert!(!next.settings().screen_capture.use_windows_keys);
    assert!(next.settings().screen_capture.windows_keys_asked);
    assert_eq!((next_sys.hooks(), next_sys.print_screen_held()), (0, 0));
    let (mut after_reset, reset_sys) = setup_in(yes_setup.folder.path());
    assert_eq!((reset_sys.hooks(), reset_sys.print_screen_held()), (0, 0));
    after_reset.settings_window_opened();
    assert!(!after_reset.ask_windows_keys());

    // Answering no leaves keys off and never asks again.
    let mut no_setup = setup();
    no_setup.controller.settings_window_opened();
    assert!(no_setup.controller.ask_windows_keys());
    no_setup.controller.answer_windows_keys(false);
    assert!(!no_setup.controller.ask_windows_keys());
    assert!(
        !no_setup
            .controller
            .settings()
            .screen_capture
            .use_windows_keys
    );
    assert!(
        no_setup
            .controller
            .settings()
            .screen_capture
            .windows_keys_asked
    );
    assert_eq!(no_setup.system.hooks(), 0);
    let (mut next_no, next_no_sys) = setup_in(no_setup.folder.path());
    assert_eq!(next_no_sys.hooks(), 0);
    next_no.settings_window_opened();
    assert!(!next_no.ask_windows_keys());
}

#[test]
fn windows_keys_prompt_esc_or_window_close_asks_next_run_at_most_once_per_run() {
    let mut setup = setup();
    setup.controller.settings_window_opened();
    assert!(setup.controller.ask_windows_keys());

    // Esc dismisses without taking keys or saving an answer.
    setup.controller.dismiss_windows_keys_prompt();
    assert!(!setup.controller.ask_windows_keys());
    assert_eq!(setup.system.hooks(), 0);
    assert!(
        !setup
            .controller
            .settings()
            .screen_capture
            .windows_keys_asked
    );
    assert!(setup.saved().is_empty());

    // Reopening the window in the same run does not ask a second time.
    setup.controller.settings_window_closed();
    setup.controller.settings_window_opened();
    assert!(!setup.controller.ask_windows_keys());

    // Shutdown writes settings.toml with windows_keys_asked = false; next run asks again.
    setup.controller.shutdown(&HostQueue::new(|| {}));
    assert!(setup.saved().contains("windows_keys_asked = false"));

    let (mut run2, sys2) = setup_in(setup.folder.path());
    assert_eq!(sys2.hooks(), 0);
    run2.settings_window_opened();
    assert!(run2.ask_windows_keys());

    // Closing the window without answering leaves it unanswered, and won't repeat this run.
    run2.settings_window_closed();
    assert!(!run2.ask_windows_keys());
    assert!(!run2.settings().screen_capture.windows_keys_asked);
    assert_eq!(sys2.hooks(), 0);
    run2.settings_window_opened();
    assert!(!run2.ask_windows_keys());

    // Third run asks again.
    let (mut run3, sys3) = setup_in(setup.folder.path());
    assert_eq!(sys3.hooks(), 0);
    run3.settings_window_opened();
    assert!(run3.ask_windows_keys());
}

#[test]
fn windows_keys_prompt_respects_disabled_module_switch_answer_and_existing_files() {
    // Screen Capture off: do not ask now; ask when it is on and the main window opens.
    let folder = TempDir::new().expect("temp folder");
    std::fs::write(
        folder.path().join("settings.toml"),
        "[screen_capture]\nenabled = false\nuse_windows_keys = false\nwindows_keys_asked = false\n",
    )
    .expect("write");
    let (mut controller, system) = setup_in(folder.path());
    controller.settings_window_opened();
    assert!(!controller.ask_windows_keys());
    assert_eq!(system.hooks(), 0);
    controller.settings_window_closed();

    controller.set_enabled(ModuleId::ScreenCapture, true);
    assert_eq!(system.hooks(), 0);
    controller.settings_window_opened();
    assert!(controller.ask_windows_keys());

    // Changing the switch in Screen Capture settings counts as an answer.
    controller.dismiss_windows_keys_prompt();
    controller.edit(|s| {
        s.screen_capture.use_windows_keys = true;
        s.screen_capture.windows_keys_asked = true;
    });
    assert_eq!(system.hooks(), 1);
    let (mut after_switch, switch_sys) = setup_in(folder.path());
    assert_eq!(switch_sys.hooks(), 1);
    after_switch.settings_window_opened();
    assert!(!after_switch.ask_windows_keys());

    // Existing user file (has content, no windows_keys_asked): keeps true without asking.
    let existing = TempDir::new().expect("temp folder");
    std::fs::write(
        existing.path().join("settings.toml"),
        "[general]\ntheme = \"dark\"\n",
    )
    .expect("write");
    let (mut old, old_sys) = setup_in(existing.path());
    assert_eq!(old_sys.hooks(), 1);
    old.settings_window_opened();
    assert!(!old.ask_windows_keys());
}
