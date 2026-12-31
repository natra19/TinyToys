//! The page and hotkey parts of AW-01.

use std::time::{Duration, Instant};

use e2e::{App, Desk, Window, hold_hotkey, wait_until};
use tt_win::input::Modifiers;

use crate::advanced_copy::let_pass;
use crate::awake::*;
use crate::common::{CHORD, f_key, wait_saved};

const VK_SPACE: u16 = 0x20;
const VK_RIGHT: u16 = 0x27;
const VK_DOWN: u16 = 0x28;

#[test]
#[ignore = "uses the real desktop"]
fn aw01_modes_by_real_clicks() {
    let Some(desk) = Desk::acquire("AW-01-clicks") else {
        return;
    };
    let power = Power::observe("AW-01-clicks");
    let app = App::launch("AW-01-clicks", &settings());
    let window = open_page(&desk, &app);
    wait_off(&window);
    overview_says(&desk, &window, |line| line == "Off");
    power.expect(false, false);

    window.click(&desk, "awake-mode-indefinite");
    wait_status(&window, "indefinite", |line| line == "Keeping awake");
    wait_selected(&window, "awake-mode-indefinite");
    power.expect(true, true);
    overview_says(&desk, &window, |line| line == "Keeping awake");
    window.click(&desk, "stop-now");
    wait_off(&window);
    power.expect(false, false);
    overview_says(&desk, &window, |line| line == "Off");

    window.click(&desk, "awake-mode-duration");
    wait_started(&window, 60);
    wait_selected(&window, "duration-60");
    let before = counts_down(&window);
    window.click(&desk, "duration-60");
    let_pass(Duration::from_millis(1500));
    let after = seconds_left(&status(&window)).expect("still counting");
    assert!(
        after < before,
        "the same preset restarted: {before} -> {after}"
    );
    power.expect(true, true);
    for (tab, minutes, short) in [
        ("duration-30", 30, "30 min"),
        ("duration-120", 120, "2 h"),
        ("duration-60", 60, "1 h"),
    ] {
        window.click(&desk, tab);
        wait_started(&window, minutes);
        wait_selected(&window, tab);
        wait_selected(&window, "awake-mode-duration");
        let expected = format!("Keeping awake, {short} left");
        overview_says(&desk, &window, |line| line == expected);
    }

    window.click(&desk, "duration-custom");
    enter(&desk, &window, "custom-duration", "45");
    wait_started(&window, 45);
    wait_saved(&app, "awake", "duration_minutes", "45");
    let before = counts_down(&window);
    for bad in ["0", "1441", "abc"] {
        enter(&desk, &window, "custom-duration", bad);
        wait_until("the duration message", || window.shows(BAD_DURATION));
        wait_selected(&window, "awake-mode-duration");
        let left = seconds_left(&status(&window)).expect("still counting");
        assert!(left <= before && left + 60 > before, "{before} -> {left}");
    }
    assert_eq!(
        crate::common::saved(&app, "awake", "duration_minutes").as_deref(),
        Some("45")
    );
    enter(&desk, &window, "custom-duration", "90");
    wait_started(&window, 90);
    wait_until("the message to go", || !window.shows(BAD_DURATION));
    overview_says(&desk, &window, |line| {
        line == "Keeping awake, 1 h 30 min left"
    });

    let until = clock_in(90);
    enter(&desk, &window, "until-time", &until);
    let prefix = format!("Keeping awake until {until}, ");
    wait_status(&window, &prefix, |line| line.starts_with(&prefix));
    wait_selected(&window, "awake-mode-until");
    wait_saved(&app, "awake", "until_time", &until);
    let left = counts_down(&window);
    assert!((88 * 60..=90 * 60).contains(&left), "{left}");
    let expected = format!("Keeping awake until {until}");
    overview_says(&desk, &window, |line| line == expected);
    for bad in ["24:00", "12:60", "soon"] {
        enter(&desk, &window, "until-time", bad);
        wait_until("the time message", || window.shows(BAD_TIME));
        wait_selected(&window, "awake-mode-until");
        assert!(status(&window).starts_with(&prefix), "{}", status(&window));
    }

    window.click(&desk, "awake-mode-off");
    wait_off(&window);
    power.expect(false, false);
    // the field still holds the bad text: choosing the mode says so and stays off
    window.click(&desk, "awake-mode-until");
    wait_until("the time message again", || window.shows(BAD_TIME));
    let_pass(Duration::from_millis(500));
    wait_off(&window);
    power.expect(false, false);
    // a good time, chosen with the radio button
    window.click(&desk, "awake-mode-indefinite");
    wait_status(&window, "indefinite", |line| line == "Keeping awake");
    assert_no_active_flag(&app);
}

/// Tabs until the focused element is `id`, or has this name when it has no id.
#[track_caller]
fn tab_until(desk: &Desk, window: &Window, id: &str) {
    for _ in 0..60 {
        if window.focused_id() == id {
            return;
        }
        let before = window.focused_id();
        window.press(desk, Modifiers::NONE, crate::common::VK_TAB);
        let start = Instant::now();
        while window.focused_id() == before && start.elapsed() < Duration::from_millis(500) {
            std::thread::yield_now();
        }
    }
    panic!(
        "Tab never reached {id}; focus is on {:?}",
        window.focused_id()
    );
}

#[test]
#[ignore = "uses the real desktop"]
fn aw01_modes_by_keyboard() {
    let Some(desk) = Desk::acquire("AW-01-keys") else {
        return;
    };
    let power = Power::observe("AW-01-keys");
    let app = App::launch("AW-01-keys", &settings());
    let window = open_page(&desk, &app);
    wait_off(&window);

    tab_until(&desk, &window, "Mode");
    let down = |id: &str| {
        window.press(&desk, Modifiers::NONE, VK_DOWN);
        wait_selected(&window, id);
    };
    down("awake-mode-indefinite");
    wait_status(&window, "indefinite", |line| line == "Keeping awake");
    power.expect(true, true);
    down("awake-mode-duration");
    wait_started(&window, 60);
    down("awake-mode-until");
    wait_status(&window, "until 18:00", |line| {
        line.starts_with("Keeping awake until 18:00, ")
    });
    down("awake-mode-off");
    wait_off(&window);
    power.expect(false, false);

    tab_until(&desk, &window, "Duration");
    // from Off the tabs only choose
    window.press(&desk, Modifiers::NONE, VK_RIGHT);
    wait_selected(&window, "duration-120");
    wait_saved(&app, "awake", "duration_minutes", "120");
    window.press(&desk, Modifiers::NONE, VK_RIGHT);
    wait_selected(&window, "duration-custom");
    let_pass(Duration::from_millis(1000));
    wait_off(&window);
    power.expect(false, false);
    // a typed preset value keeps the Custom tab, its field and the focus
    tab_until(&desk, &window, "custom-duration");
    replace_and_accept(&desk, &window, "custom-duration", "30");
    wait_started(&window, 30);
    wait_saved(&app, "awake", "duration_minutes", "30");
    power.expect(true, true);
    counts_down(&window);
    wait_selected(&window, "duration-custom");
    assert_eq!(
        window.element("custom-duration").value().as_deref(),
        Some("30")
    );
    assert_eq!(window.focused_id(), "custom-duration");
    tab_until(&desk, &window, "until-time");
    let until = clock_in(150);
    replace_and_accept(&desk, &window, "until-time", &until);
    let prefix = format!("Keeping awake until {until}, ");
    wait_status(&window, &prefix, |line| line.starts_with(&prefix));
    tab_until(&desk, &window, "stop-now");
    window.press(&desk, Modifiers::NONE, VK_SPACE);
    wait_off(&window);
    power.expect(false, false);
    // the button is disabled now: Tab goes on from its place, to the next control
    window.press(&desk, Modifiers::NONE, crate::common::VK_TAB);
    wait_until("the focus to move on to the modes", || {
        window.focused_id() == "Mode"
    });
    window.press(&desk, Modifiers::NONE, VK_DOWN);
    wait_selected(&window, "awake-mode-indefinite");
}

fn minimized(window: &Window) -> bool {
    let handle = window.handle();
    let mut iconic = false;
    let _ = winsafe::EnumWindows(|w| {
        if w.ptr() as isize == handle {
            iconic = w.IsIconic();
        }
        true
    });
    iconic
}

#[test]
#[ignore = "uses the real desktop"]
fn aw01_countdown_after_minimize_and_restore() {
    let Some(desk) = Desk::acquire("AW-01-minimize") else {
        return;
    };
    let power = Power::observe("AW-01-minimize");
    let app = App::launch("AW-01-minimize", &settings());
    let window = open_page(&desk, &app);
    window.click(&desk, "awake-mode-duration");
    wait_started(&window, 60);
    let before = counts_down(&window);
    let at = Instant::now();
    window.minimize();
    wait_until("the window to be minimized", || minimized(&window));
    let_pass(Duration::from_secs(8));
    power.expect(true, true);
    window.restore();
    wait_until("the window to be restored", || !minimized(&window));
    let restored = Instant::now();
    let passed = u32::try_from(at.elapsed().as_secs()).expect("seconds");
    let expected = before - passed;
    let line = wait_status(&window, "the time left after the restore", |line| {
        seconds_left(line).is_some_and(|left| left <= expected + 1)
    });
    assert!(
        restored.elapsed() < Duration::from_secs(3),
        "the countdown was stale for {:?}",
        restored.elapsed()
    );
    let left = seconds_left(&line).expect("seconds");
    assert!(left + 4 >= expected, "{left}, expected about {expected}");
    counts_down(&window);
}

#[test]
#[ignore = "uses the real desktop"]
fn aw01_hotkey_and_keep_screen_on() {
    let Some(desk) = Desk::acquire("AW-01-hotkey") else {
        return;
    };
    let power = Power::observe("AW-01-hotkey");
    let app = App::launch("AW-01-hotkey", &settings());
    wait_until("the hotkey to be registered", || {
        hold_hotkey(CHORD, f_key(TOGGLE)).is_none()
    });
    let window = open_page(&desk, &app);
    let hotkey = || window.press(&desk, CHORD, f_key(TOGGLE));

    // never used: indefinitely
    hotkey();
    wait_status(&window, "indefinite", |line| line == "Keeping awake");
    power.expect(true, true);
    hotkey();
    wait_off(&window);
    power.expect(false, false);

    window.click(&desk, "awake-mode-duration");
    window.click(&desk, "duration-30");
    wait_started(&window, 30);
    hotkey();
    wait_off(&window);
    power.expect(false, false);
    hotkey();
    wait_started(&window, 30);
    wait_selected(&window, "awake-mode-duration");
    power.expect(true, true);

    // the screen option keeps the end
    let before = counts_down(&window);
    let at = Instant::now();
    window.click(&desk, "switch-keep-screen-on");
    wait_saved(&app, "awake", "keep_screen_on", "false");
    power.expect(true, false);
    let after = seconds_left(&status(&window)).expect("still counting");
    let passed = u32::try_from(at.elapsed().as_secs()).expect("seconds") + 2;
    assert!(
        after <= before && after + passed >= before,
        "{before} -> {after}"
    );
    window.click(&desk, "switch-keep-screen-on");
    wait_saved(&app, "awake", "keep_screen_on", "true");
    power.expect(true, true);
    assert!(seconds_left(&status(&window)).expect("counting") <= after);

    let until = clock_in(75);
    enter(&desk, &window, "until-time", &until);
    let prefix = format!("Keeping awake until {until}, ");
    wait_status(&window, &prefix, |line| line.starts_with(&prefix));
    hotkey();
    wait_off(&window);
    hotkey();
    wait_status(&window, &prefix, |line| line.starts_with(&prefix));
    hotkey();
    wait_off(&window);
    power.expect(false, false);
}
