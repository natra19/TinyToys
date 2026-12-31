use slint::Model;
use tt_core::{Hotkey, TrayItem};

use super::*;

type Offered = Vec<(ModuleId, Vec<TrayItem>)>;

fn hotkeys(action: &str) -> Option<Hotkey> {
    let text = match action {
        "open-tinytoys" => "Alt+Shift+Space",
        "open-quick-access" => "Alt+Space",
        "record-screen" => "Win+Shift+E",
        "capture-window" => "Ctrl+Alt+W",
        "clear-collection" => "Ctrl+Alt+K",
        "pick-color" => "Win+Shift+X",
        _ => return None,
    };
    text.parse().ok()
}

fn menu_of(runs: &[ModuleId], quick_access: bool, awake: bool, offered: &Offered) -> Menu {
    model::build(&model::State {
        quick_access,
        awake,
        runs: &|module| runs.contains(&module),
        offered,
        shortcut: &hotkeys,
        windows_keys: false,
    })
}

fn labels(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.label.as_str()).collect()
}

#[test]
fn the_menu_holds_the_highlights_in_order_with_their_shortcuts() {
    let menu = menu_of(&TOOLS, true, true, &Vec::new());
    assert_eq!(menu.open, "Open TinyToys\tAlt+Shift+Space");
    assert_eq!(menu.quick.as_deref(), Some("Quick Access\tAlt+Space"));
    assert_eq!(
        labels(&menu.tools),
        [
            "Capture screen",
            "Capture active window\tCtrl+Alt+W",
            "Record screen\tWin+Shift+E",
            "Pick a color\tWin+Shift+X",
            "New note",
            "Performance",
            "Keep awake",
        ]
    );
    let checked: Vec<bool> = menu.tools.iter().map(|row| row.checked).collect();
    assert_eq!(checked, [false, false, false, false, false, false, true]);
    assert!(menu.running.is_empty());
}

#[test]
fn the_windows_capture_keys_are_shown_while_they_are_in_use() {
    let offered = vec![(
        ModuleId::ScreenCapture,
        vec![TrayItem::new(
            "Stop recording",
            screen_capture::STOP_RECORDING,
        )],
    )];
    let menu = model::build(&model::State {
        quick_access: false,
        awake: false,
        runs: &|module| module == ModuleId::ScreenCapture,
        offered: &offered,
        shortcut: &hotkeys,
        windows_keys: true,
    });
    assert_eq!(
        labels(&menu.tools),
        ["Capture screen\tPrtSc", "Capture active window\tAlt+PrtSc"]
    );
    assert_eq!(labels(&menu.running), ["Stop recording\tWin+Shift+R"]);
}

#[test]
fn a_tool_that_is_off_and_quick_access_off_leave_no_entry() {
    let menu = menu_of(&[ModuleId::DeskNotes], false, false, &Vec::new());
    assert_eq!(menu.quick, None);
    assert_eq!(labels(&menu.tools), ["New note"]);
    let empty = model::build(&model::State {
        quick_access: false,
        awake: false,
        runs: &|_| false,
        offered: &Vec::new(),
        shortcut: &|_| None,
        windows_keys: false,
    });
    assert!(empty == Menu::default());
}

#[test]
fn entries_of_a_running_state_are_there_only_while_it_lasts() {
    let mut pause = TrayItem::new("Pause recording", "pause-recording");
    pause.enabled = false;
    let offered = vec![
        (
            ModuleId::ScreenCapture,
            vec![
                TrayItem::new("Stop recording", screen_capture::STOP_RECORDING),
                pause,
            ],
        ),
        (
            ModuleId::AdvancedCopy,
            vec![TrayItem::new(
                "Clear collection (2 items)",
                "clear-collection",
            )],
        ),
    ];
    let menu = menu_of(&TOOLS, false, false, &offered);
    assert_eq!(
        labels(&menu.running),
        [
            "Stop recording\tWin+Shift+E",
            "Pause recording",
            "Clear collection (2 items)\tCtrl+Alt+K",
        ]
    );
    assert!(!menu.running[1].enabled);
    assert!(!labels(&menu.tools).iter().any(|l| l.starts_with("Record")));
}

#[test]
fn the_menu_changes_only_when_it_differs_and_is_closed() {
    i_slint_backend_testing::init_no_event_loop();
    let tray = AppTray::new().expect("tray");
    let note = || menu_of(&[ModuleId::DeskNotes], false, false, &Vec::new());
    let color = || menu_of(&[ModuleId::ColorPicker], false, false, &Vec::new());
    let label = || tray.get_tools().row_data(0).map(|entry| entry.label);
    show(&tray, note(), false);
    let first = tray.get_tools();
    show(&tray, note(), false);
    assert!(tray.get_tools() == first, "same menu, same model");
    show(&tray, color(), true);
    assert!(tray.get_tools() == first, "the open menu is left alone");
    assert_eq!(label(), Some("New note".into()));
    show(&tray, color(), false);
    assert_eq!(label(), Some("Pick a color\tWin+Shift+X".into()));
}

#[test]
fn a_picked_entry_reaches_its_tool_and_sets_the_menu_again() {
    i_slint_backend_testing::init_no_event_loop();
    let tray = AppTray::new().expect("tray");
    let awake = || menu_of(&[ModuleId::Awake], false, false, &Vec::new());
    show(&tray, awake(), false);
    let first = tray.get_tools();
    let picked = Rc::new(RefCell::new(Vec::new()));
    let log = picked.clone();
    wire_pick(&tray, move |module, action| {
        log.borrow_mut().push((module, action));
    });
    let entry = first.row_data(0).expect("an entry");
    tray.invoke_pick(entry.tool, entry.action);
    assert_eq!(*picked.borrow(), [(ModuleId::Awake, "awake-toggle".into())]);
    show(&tray, awake(), false);
    assert!(tray.get_tools() != first, "a new model");
}

#[test]
fn an_ampersand_in_a_label_is_shown_and_not_a_mnemonic() {
    let offered = vec![(ModuleId::AdvancedCopy, vec![TrayItem::new("A & B", "a")])];
    let menu = menu_of(&[], false, false, &offered);
    assert_eq!(labels(&menu.running), ["A && B"]);
}

#[test]
fn open_tinytoys_tray_label_follows_registered_shortcut_changes() {
    i_slint_backend_testing::init_no_event_loop();
    let tray = AppTray::new().expect("tray");
    let build_for = |key: Option<&str>| {
        let parsed = key.map(|k| k.parse::<Hotkey>().expect("hotkey"));
        model::build(&model::State {
            quick_access: false,
            awake: false,
            runs: &|_| false,
            offered: &Vec::new(),
            shortcut: &move |action| (action == "open-tinytoys").then_some(parsed).flatten(),
            windows_keys: false,
        })
    };
    show(&tray, build_for(Some("Alt+Shift+Space")), false);
    assert_eq!(tray.get_open_label(), "Open TinyToys\tAlt+Shift+Space");
    show(&tray, build_for(Some("Ctrl+Alt+Shift+Space")), false);
    assert_eq!(tray.get_open_label(), "Open TinyToys\tCtrl+Alt+Shift+Space");
    show(&tray, build_for(None), false);
    assert_eq!(tray.get_open_label(), "Open TinyToys");
}
