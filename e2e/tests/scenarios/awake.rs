//! What the Awake scenarios share: settings, status, countdown and the power state.

use std::time::{Duration, Instant};

use e2e::{App, Desk, TIMEOUT, Window, wait_until};
use tt_win::input::Modifiers;
use tt_win::test_support::{ExecutionState, execution_state};
use tt_win::window_style::{Rect, move_window};

use crate::common::{VK_ENTER, go_to};

pub const VK_A: u16 = 0x41;
pub const TOGGLE: u16 = 11;
pub const CTRL: Modifiers = Modifiers {
    ctrl: true,
    alt: false,
    shift: false,
    win: false,
};

pub const BAD_DURATION: &str = "Enter a duration from 1 to 1440 minutes.";
pub const BAD_TIME: &str = "Enter a valid time.";

/// Only Awake, with the toggle hotkey without Win.
pub fn settings() -> String {
    let mut text = format!(
        "[general]\nplay_sounds = false\n[awake]\ntoggle_hotkey = \"Ctrl+Alt+Shift+F{TOGGLE}\"\n"
    );
    for tool in [
        "advanced_copy",
        "always_on_top",
        "color_picker",
        "desk_notes",
    ] {
        text.push_str(&format!("[{tool}]\nenabled = false\n"));
    }
    text
}

/// What the system was asked for before the app ran. A bit that another program had already set
/// says nothing about the app.
pub struct Power {
    id: &'static str,
    before: ExecutionState,
}

impl Power {
    pub fn observe(id: &'static str) -> Self {
        let before = execution_state().expect("execution state");
        println!("{id}: execution state before: {before:?}");
        if before.system {
            println!("{id}: NOT OBSERVABLE: another program already keeps the system running");
        }
        if before.display {
            println!("{id}: NOT OBSERVABLE: another program already keeps the screen on");
        }
        Self { id, before }
    }

    /// Waits until the bits that can be observed are these.
    #[track_caller]
    pub fn expect(&self, system: bool, display: bool) {
        let start = Instant::now();
        loop {
            let now = execution_state().expect("execution state");
            let system_ok = self.before.system || now.system == system;
            let display_ok = self.before.display || now.display == display;
            if system_ok && display_ok {
                return;
            }
            assert!(
                start.elapsed() < TIMEOUT,
                "{}: power state {now:?}, wanted system {system}, screen {display}",
                self.id
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// As tall as the screen allows, so that the whole page can be clicked.
pub fn enlarge(window: &Window) {
    let screen = winsafe::GetSystemMetrics(winsafe::co::SM::CYSCREEN);
    let rect = Rect {
        x: 60,
        y: 0,
        width: 1300,
        height: screen - 60,
    };
    move_window(window.handle(), rect).expect("resize");
}

/// The settings window on the Awake page, in front.
pub fn open_page(desk: &Desk, app: &App) -> Window {
    let window = app.open_settings();
    window.activate(desk);
    enlarge(&window);
    go_to(desk, &window, "nav-awake", "awake-status");
    window
}

pub fn status(window: &Window) -> String {
    window.element("awake-status").name()
}

#[track_caller]
pub fn wait_status(window: &Window, what: &str, matches: impl Fn(&str) -> bool) -> String {
    let start = Instant::now();
    loop {
        let line = window.try_element("awake-status").map(|e| e.name());
        if let Some(line) = line.as_deref().filter(|line| matches(line)) {
            return line.to_owned();
        }
        assert!(
            start.elapsed() < TIMEOUT,
            "the status is {line:?}, not {what}"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// The seconds of "..., m:ss left" or "..., h:mm:ss left".
pub fn seconds_left(line: &str) -> Option<u32> {
    let clock = line.strip_suffix(" left")?.rsplit(", ").next()?;
    clock
        .split(':')
        .try_fold(0, |sum, part| Some(sum * 60 + part.parse::<u32>().ok()?))
}

/// Waits for a countdown of `minutes` that has only just begun.
#[track_caller]
pub fn wait_started(window: &Window, minutes: u32) -> u32 {
    let full = minutes * 60;
    let line = wait_status(
        window,
        &format!("a new countdown of {minutes} min"),
        |line| {
            line.starts_with("Keeping awake, ")
                && seconds_left(line).is_some_and(|left| left <= full && left + 15 >= full)
        },
    );
    seconds_left(&line).expect("seconds")
}

/// The countdown on the page really goes down.
#[track_caller]
pub fn counts_down(window: &Window) -> u32 {
    let first = seconds_left(&status(window)).expect("a countdown");
    let mut now = first;
    wait_until("the countdown to go down twice", || {
        now = seconds_left(&status(window)).unwrap_or(now);
        now + 2 <= first
    });
    now
}

#[track_caller]
pub fn wait_selected(window: &Window, id: &str) {
    wait_until(&format!("{id} to be selected"), || {
        window.try_element(id).and_then(|e| e.selected()) == Some(true)
    });
}

/// Off: the line, the radio, "Stop now" disabled.
#[track_caller]
pub fn wait_off(window: &Window) {
    wait_status(window, "Off", |line| line == "Off");
    wait_selected(window, "awake-mode-off");
    wait_until("Stop now to be disabled", || {
        window.try_element("stop-now").map(|e| e.is_enabled()) == Some(false)
    });
}

/// The Overview shows `expected`; returns to the Awake page.
#[track_caller]
pub fn overview_says(desk: &Desk, window: &Window, expected: impl Fn(&str) -> bool) {
    go_to(desk, window, "nav-overview", "status-awake");
    let mut seen = String::new();
    let start = Instant::now();
    while !expected(&seen) {
        assert!(start.elapsed() < TIMEOUT, "the Overview says {seen:?}");
        seen = window.element("status-awake").name();
    }
    go_to(desk, window, "nav-awake", "awake-status");
}

/// Replaces the text of a field with real keys and presses Enter.
#[track_caller]
pub fn enter(desk: &Desk, window: &Window, id: &str, text: &str) {
    window.click(desk, id);
    replace_and_accept(desk, window, id, text);
}

#[track_caller]
pub fn replace_and_accept(desk: &Desk, window: &Window, id: &str, text: &str) {
    window.press(desk, CTRL, VK_A);
    window.type_text(desk, text);
    wait_until(&format!("{id} to hold {text}"), || {
        window.element(id).value().as_deref() == Some(text)
    });
    window.press(desk, Modifiers::NONE, VK_ENTER);
}

/// The local time `minutes` from now, as `HH:MM`.
pub fn clock_in(minutes: u32) -> String {
    let now = winsafe::GetLocalTime();
    let total = (u32::from(now.wHour) * 60 + u32::from(now.wMinute) + minutes) % (24 * 60);
    format!("{:02}:{:02}", total / 60, total % 60)
}

/// The settings file holds the documented keys only: nothing about an active mode.
#[track_caller]
pub fn assert_no_active_flag(app: &App) {
    let settings = app.settings();
    let awake = settings.get("awake").and_then(|t| t.as_table());
    let allowed = [
        "enabled",
        "last_mode",
        "duration_minutes",
        "until_time",
        "keep_screen_on",
        "toggle_hotkey",
    ];
    for key in awake.expect("[awake]").keys() {
        assert!(allowed.contains(&key.as_str()), "unexpected key {key}");
    }
    // keys only: a value such as `monitor = "active"` of another tool is no flag
    assert!(
        !has_key_saying(&settings, "active"),
        "{}",
        app.settings_text()
    );
}

fn has_key_saying(table: &toml::Table, part: &str) -> bool {
    table.iter().any(|(key, value)| {
        key.to_lowercase().contains(part)
            || value
                .as_table()
                .is_some_and(|inner| has_key_saying(inner, part))
    })
}
