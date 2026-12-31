//! The tray part of AW-01: `Keep awake` and its check mark.

use e2e::{App, Desk, tray_menu_named};

use crate::awake::*;

/// The names the taskbar may give the icon for a tooltip: Windows 11 puts the program's name
/// in front of a tooltip that does not hold it.
fn names(tooltip: &str) -> [String; 2] {
    [format!("TinyToys {tooltip}"), tooltip.to_owned()]
}

/// The icon's names that a mode of `minutes` may have now: the end is within a minute.
pub fn until_tooltips(minutes: u32) -> Vec<String> {
    [minutes, minutes - 1, minutes + 1]
        .iter()
        .flat_map(|&m| names(&format!("Keeping awake until {}", clock_in(m))))
        .collect()
}

pub fn off_tooltip() -> Vec<String> {
    vec!["TinyToys".to_owned()]
}

pub fn indefinite_tooltip() -> Vec<String> {
    names("Keeping awake").to_vec()
}

#[test]
#[ignore = "uses the real desktop"]
fn aw01_tray_keep_awake() {
    let Some(desk) = Desk::acquire("AW-01-tray") else {
        return;
    };
    let power = Power::observe("AW-01-tray");
    let app = App::launch("AW-01-tray", &settings());
    let window = open_page(&desk, &app);

    let Some(menu) = tray_menu_named(app.pid(), &off_tooltip()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    assert_eq!(menu.item("Keep awake").checked(), Some(false));
    menu.item("Keep awake").invoke();
    wait_status(&window, "indefinite", |line| line == "Keeping awake");
    power.expect(true, true);

    let menu = tray_menu_named(app.pid(), &indefinite_tooltip()).expect("tray, on");
    assert_eq!(menu.item("Keep awake").checked(), Some(true));
    menu.item("Keep awake").invoke();
    wait_off(&window);
    power.expect(false, false);
}
