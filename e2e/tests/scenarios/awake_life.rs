//! AW-02 to AW-04: expiry, disable and quit, and no restore after a restart.

use std::time::{Duration, Instant};

use e2e::{
    App, Desk, Window, hold_hotkey, notices_of, tray_menu, tray_menu_named, wait_tray_icon,
    wait_until,
};

use crate::advanced_copy::let_pass;
use crate::awake::*;
use crate::awake_tray::{indefinite_tooltip, off_tooltip};
use crate::common::{CHORD, f_key, wait_saved};

const SWITCH: &str = "switch-awake";

#[test]
#[ignore = "uses the real desktop"]
fn aw02_a_one_minute_duration_ends() {
    let Some(desk) = Desk::acquire("AW-02") else {
        return;
    };
    let power = Power::observe("AW-02");
    let app = App::launch("AW-02", &settings());
    let window = open_page(&desk, &app);
    window.click(&desk, "awake-mode-duration");
    window.click(&desk, "duration-custom");
    let asked = Instant::now();
    enter(&desk, &window, "custom-duration", "1");
    // the custom field is entered while a 60 min countdown runs
    wait_started(&window, 1);
    let started = Instant::now();
    power.expect(true, true);
    counts_down(&window);

    let limit = Duration::from_secs(90);
    loop {
        // the notice stays for a few seconds only: it is looked for with cheap Win32 calls
        if notices_of(app.pid()).iter().any(|w| w.shows("Awake ended")) {
            break;
        }
        assert!(started.elapsed() < limit, "no notice after {limit:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (since_asked, since_started) = (asked.elapsed(), started.elapsed());
    println!("AW-02: notice {since_started:?} after the countdown showed");
    assert!(
        since_asked >= Duration::from_secs(60),
        "early: {since_asked:?}"
    );
    assert!(
        since_started <= Duration::from_secs(65),
        "late: {since_started:?}"
    );
    wait_off(&window);
    power.expect(false, false);
    overview_says(&desk, &window, |line| line == "Off");
    assert!(!app.has_ended());
    wait_tray_icon("the tooltip of an idle app", &off_tooltip()[0]);
}

fn keeping(window: &Window, desk: &Desk) {
    window.click(desk, "awake-mode-indefinite");
    wait_status(window, "indefinite", |line| line == "Keeping awake");
}

#[test]
#[ignore = "uses the real desktop"]
fn aw03_disable_and_quit_release_the_request() {
    let Some(desk) = Desk::acquire("AW-03") else {
        return;
    };
    let power = Power::observe("AW-03");
    let mut app = App::launch("AW-03", &settings());
    let window = open_page(&desk, &app);
    keeping(&window, &desk);
    power.expect(true, true);

    window.click(&desk, SWITCH);
    wait_saved(&app, "awake", "enabled", "false");
    wait_status(&window, "Off", |line| line == "Off");
    power.expect(false, false);
    wait_until("the hotkey to be free", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_some()
    });
    match tray_menu(app.pid()) {
        Some(menu) => {
            assert!(!menu.has_item("Keep awake"), "the entry of a disabled tool");
            menu.item("Open TinyToys").invoke();
        }
        None => println!("AW-03: the tray menu of the disabled tool was not checked"),
    }
    window.activate(&desk);

    window.click(&desk, SWITCH);
    wait_saved(&app, "awake", "enabled", "true");
    wait_until("the hotkey again", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_none()
    });
    let_pass(Duration::from_millis(500));
    wait_off(&window);
    power.expect(false, false);

    keeping(&window, &desk);
    power.expect(true, true);
    let Some(menu) = tray_menu_named(app.pid(), &indefinite_tooltip()) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    power.expect(false, false);
}

/// Off after a start, with the choices of `set_choices`.
#[track_caller]
fn assert_off_with_choices(desk: &Desk, app: &App, power: &Power, until: &str) -> Window {
    let window = open_page(desk, app);
    wait_off(&window);
    power.expect(false, false);
    overview_says(desk, &window, |line| line == "Off");
    wait_selected(&window, "duration-custom");
    assert_eq!(
        window.element("custom-duration").value().as_deref(),
        Some("45")
    );
    assert_eq!(window.element("until-time").value().as_deref(), Some(until));
    assert_eq!(
        window.element("switch-keep-screen-on").toggled(),
        Some(false)
    );
    assert_no_active_flag(app);
    window
}

#[test]
#[ignore = "uses the real desktop"]
fn aw04_nothing_is_restored_after_quit_or_kill() {
    let Some(desk) = Desk::acquire("AW-04") else {
        return;
    };
    let power = Power::observe("AW-04");
    let mut app = App::launch("AW-04", &settings());
    let window = open_page(&desk, &app);
    let until = clock_in(200);
    window.click(&desk, "switch-keep-screen-on");
    wait_saved(&app, "awake", "keep_screen_on", "false");
    enter(&desk, &window, "until-time", &until);
    wait_saved(&app, "awake", "until_time", &until);
    window.click(&desk, "duration-custom");
    enter(&desk, &window, "custom-duration", "45");
    wait_started(&window, 45);
    wait_saved(&app, "awake", "duration_minutes", "45");
    wait_saved(&app, "awake", "last_mode", "duration");
    power.expect(true, false);

    // quit while active
    let tooltips = crate::awake_tray::until_tooltips(45);
    let Some(menu) = tray_menu_named(app.pid(), &tooltips) else {
        desk.skip("UI Automation cannot reach the tray icon or its menu");
        return;
    };
    menu.item("Quit").invoke();
    app.wait_ended();
    power.expect(false, false);
    assert_no_active_flag(&app);
    app.start_again();
    wait_tray_icon("the icon of an idle app", &off_tooltip()[0]);
    let window = assert_off_with_choices(&desk, &app, &power, &until);

    // the last mode is one of the choices kept
    window.press(&desk, CHORD, f_key(TOGGLE));
    wait_started(&window, 45);
    power.expect(true, false);

    // kill while active
    app.kill();
    power.expect(false, false);
    assert_no_active_flag(&app);
    app.start_again();
    let window = assert_off_with_choices(&desk, &app, &power, &until);
    window.press(&desk, CHORD, f_key(TOGGLE));
    wait_started(&window, 45);
}
