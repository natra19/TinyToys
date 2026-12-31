//! CP-03: every way out of a pick leaves the screen free and the clipboard as it was.

use e2e::{App, Desk, hold_hotkey, tray_menu, wait_until};
use tt_win::input::Modifiers;
use tt_win::screen_pick::probe::mouse_button;
use tt_win::test_support::{EditKind, TestWindow, WindowOptions};

use crate::color_picker_support::*;
use crate::common::{CHORD, SETTINGS, VK_ESCAPE, go_to, wait_saved};
use crate::history::history_enabled;

/// The ids of the history entries, no content: a full history keeps its count when it grows.
fn history_ids() -> Option<Vec<String>> {
    history_enabled()
        .then(|| tt_win::clipboard_history::ids(std::time::Duration::from_secs(5)).ok())
        .flatten()
}

/// Nothing was copied, nothing is stuck and nothing reached the test window.
#[track_caller]
fn untouched(app: &App, scene: &Scene, sequence: u32, what: &str) {
    wait_gone(app);
    assert_eq!(
        tt_win::clipboard::sequence_number(),
        sequence,
        "{what} changed the clipboard"
    );
    assert_no_modifier();
    let (_, buttons, menus) = scene.canvas.received();
    assert_eq!(
        (buttons, menus),
        (0, 0),
        "{what}: the mouse reached the window"
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn cp03_cancel_leaves_everything_as_it_was() {
    let Some(desk) = Desk::acquire("CP-03") else {
        return;
    };
    let Some(_clipboard) = keep_clipboard(&desk) else {
        return;
    };
    let held = history_ids();
    let mut app = App::launch("CP-03", SETTINGS);
    let scene = Scene::open();
    let other = TestWindow::open(EditKind::Edit, WindowOptions::default()).expect("test window");
    let sequence = tt_win::clipboard::sequence_number();

    scene.pick(&desk, &app);
    hover(&desk, &app, scene.at(50, 100));
    wait_code(&app, A);
    key(&desk, &app, Modifiers::NONE, VK_ESCAPE);
    untouched(&app, &scene, sequence, "Esc");
    scene.wait_front();

    scene.pick(&desk, &app);
    hover(&desk, &app, scene.at(50, 100));
    right_click(&desk, &app);
    untouched(&app, &scene, sequence, "a right click");
    scene.wait_front();

    scene.pick(&desk, &app);
    key(&desk, &app, CHORD, PICK);
    untouched(&app, &scene, sequence, "the hotkey again");
    scene.wait_front();

    scene.pick(&desk, &app);
    assert!(other.focus(), "the other window did not come to the front");
    untouched(&app, &scene, sequence, "a focus loss");
    let chosen = other.target().expect("test window");
    assert!(
        chosen.is_foreground(),
        "the focus was taken back from the chosen window"
    );

    switch_off(&desk, &app, &scene, sequence);
    quit(&desk, &mut app, &scene, sequence);

    let after = history_ids();
    let count = |ids: &Option<Vec<String>>| ids.as_ref().map(Vec::len);
    println!(
        "CP-03: history holds {:?} before, {:?} after",
        count(&held),
        count(&after)
    );
    assert!(after == held, "the history changed");
    assert_no_codes(&app);
}

fn right_click(desk: &Desk, app: &App) {
    in_front(app);
    desk.session.check_user_idle().expect("nobody there");
    mouse_button(true, true);
    mouse_button(true, false);
}

/// The overlay covers the settings window, so the switch is used through UI Automation, as an
/// assistive tool would: the only way to reach it that does not end the pick by itself.
fn switch_off(desk: &Desk, app: &App, scene: &Scene, sequence: u32) {
    let window = app.open_settings();
    window.activate(desk);
    go_to(desk, &window, "nav-color-picker", "pick-color");
    assert!(
        hold_hotkey(CHORD, PICK).is_none(),
        "the app does not hold its hotkey"
    );
    scene.pick(desk, app);
    window.element("switch-color-picker").toggle();
    wait_saved(app, "color_picker", "enabled", "false");
    untouched(app, scene, sequence, "switching the tool off");
    // using the switch may activate the settings window, which is then the user's choice: the
    // keyboard is there or back in the test window, never left nowhere
    wait_until("the keyboard in a window of the test", || {
        scene.target().is_foreground() || window.target().is_foreground()
    });
    println!(
        "CP-03: after switching off the settings window has the focus: {}",
        window.target().is_foreground()
    );
    wait_until("the hotkey to be released", || {
        hold_hotkey(CHORD, PICK).is_some()
    });
    window.element("switch-color-picker").toggle();
    wait_saved(app, "color_picker", "enabled", "true");
    wait_until("the hotkey to be taken again", || {
        hold_hotkey(CHORD, PICK).is_none()
    });
    window.close();
    wait_until("the settings window closed", || {
        app.settings_window().is_none()
    });
}

/// Quit from the tray menu while picking.
fn quit(desk: &Desk, app: &mut App, scene: &Scene, sequence: u32) {
    scene.pick(desk, app);
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("the tray menu cannot be reached: quitting while picking is not verified");
        return;
    };
    menu.item("Quit").invoke();
    wait_until("the app to quit", || app.has_ended());
    assert_eq!(tt_win::clipboard::sequence_number(), sequence, "quitting");
    assert_no_modifier();
    assert_eq!(scene.canvas.received().1, 0);
    assert!(
        hold_hotkey(CHORD, PICK).is_some(),
        "the hotkey is still registered"
    );
}
