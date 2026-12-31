//! SH-12: quit from the tray menu.

use e2e::{App, Desk, tray_menu, wait_until};

use crate::common::SETTINGS;

#[test]
#[ignore = "uses the real desktop"]
fn sh12_quit_from_the_tray_menu() {
    let Some(desk) = Desk::acquire("SH-12") else {
        return;
    };
    let app = App::launch("SH-12", SETTINGS);
    let Some(menu) = tray_menu(app.pid()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    wait_until("the app to quit", || app.has_ended());
    assert!(app.log().contains("start"));
}
