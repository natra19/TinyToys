//! Data and callbacks of the groups in `ui/pages/awake.slint`.

use std::rc::Rc;

use slint::{ComponentHandle, SharedString};
use tt_core::Settings;
use tt_core::awake::Mode;
use tt_core::settings::{Awake, TimeOfDay};

use crate::app::App;
use crate::ui::{AwakeState, MainWindow};

const CUSTOM: i32 = 3;
/// `AwakeState.mode` of "Keep awake for".
const DURATION: i32 = 2;
const PRESETS: [u16; 3] = [30, 60, 120];
const BAD_DURATION: &str = "Enter a duration from 1 to 1440 minutes.";
const BAD_TIME: &str = "Enter a valid time.";

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let awake = app.shared.awake.clone();
    wire_choices(window, app, move |mode| awake.choose(mode));
    let state = window.global::<AwakeState>();
    let weak = Rc::downgrade(app);
    state.on_set_keep_screen_on(move |on| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| settings.awake.keep_screen_on = on);
            });
        }
    });
    let weak = Rc::downgrade(app);
    state.on_tick(move || {
        if let Some(app) = weak.upgrade() {
            app.redraw_countdown();
        }
    });
}

/// The controls that start or stop a mode; `choose` carries it out. A field starts its mode on
/// Enter only: Slint also takes the focus away when another window is activated, halfway
/// through typing.
fn wire_choices(window: &MainWindow, app: &Rc<App>, choose: impl Fn(Mode) + Clone + 'static) {
    let weak = Rc::downgrade(app);
    let stored = move || {
        let app = weak.upgrade()?;
        let controller = app.controller.try_borrow().ok()?;
        Some(controller.settings().awake.clone())
    };
    let weak = Rc::downgrade(app);
    let store = move |minutes| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| settings.awake.duration_minutes = minutes);
            });
        }
    };
    connect(window, stored, store, choose);
}

fn connect(
    window: &MainWindow,
    stored: impl Fn() -> Option<Awake> + Clone + 'static,
    store: impl Fn(u16) + 'static,
    choose: impl Fn(Mode) + Clone + 'static,
) {
    let state = window.global::<AwakeState>();
    let (weak, settings, start) = (window.as_weak(), stored.clone(), choose.clone());
    state.on_choose_mode(move |choice| {
        let (Some(window), Some(settings)) = (weak.upgrade(), settings()) else {
            return;
        };
        let state = window.global::<AwakeState>();
        // choosing what is already chosen must not start the countdown again
        if choice == state.get_mode() {
            return;
        }
        state.set_custom_error(SharedString::new());
        state.set_time_error(SharedString::new());
        match choice {
            0 => start(Mode::Off),
            1 => start(Mode::Indefinite),
            2 if state.get_preset() == CUSTOM => {
                start_duration(&window, &state.get_custom_draft(), &start);
            }
            2 => start(Mode::For {
                minutes: settings.duration_minutes,
            }),
            _ => start_until(&window, &state.get_time_draft(), &start),
        }
    });
    let (weak, settings, start) = (window.as_weak(), stored.clone(), choose.clone());
    state.on_choose_preset(move |choice| {
        let (Some(window), Some(settings)) = (weak.upgrade(), settings()) else {
            return;
        };
        choose_preset(&window, choice, settings.duration_minutes, &store, &start);
    });
    let (weak, start) = (window.as_weak(), choose.clone());
    state.on_accept_custom(move |text| {
        if let Some(window) = weak.upgrade() {
            start_duration(&window, &text, &start);
        }
    });
    let weak = window.as_weak();
    let start = choose.clone();
    state.on_accept_time(move |text| {
        if let Some(window) = weak.upgrade() {
            start_until(&window, &text, &start);
        }
    });
    state.on_stop_now(move || choose(Mode::Off));
}

/// A tab chooses a duration and starts nothing, except that another one restarts a running
/// "Keep awake for".
fn choose_preset(
    window: &MainWindow,
    choice: i32,
    current: u16,
    store: &impl Fn(u16),
    start: &impl Fn(Mode),
) {
    let state = window.global::<AwakeState>();
    state.set_custom_chosen(choice == CUSTOM);
    state.set_custom_error(SharedString::new());
    // "Custom" only shows the field
    state.set_preset(choice);
    let preset = usize::try_from(choice).ok().and_then(|at| PRESETS.get(at));
    match preset {
        Some(&minutes) if minutes != current && state.get_mode() == DURATION => {
            start(Mode::For { minutes });
        }
        Some(&minutes) if minutes != current => store(minutes),
        _ => {}
    }
}

/// Starts the duration in `text`, or says why not and keeps the current mode.
fn start_duration(window: &MainWindow, text: &str, start: &impl Fn(Mode)) {
    let state = window.global::<AwakeState>();
    let minutes = minutes(text);
    let error = if minutes.is_some() { "" } else { BAD_DURATION };
    state.set_custom_error(error.into());
    if let Some(minutes) = minutes {
        // entered here: the value this stores must not move the tabs away from the field
        let typed = SharedString::from(minutes.to_string());
        state.set_stored_minutes(typed.clone());
        state.set_custom_draft(typed);
        state.set_custom_chosen(true);
        start(Mode::For { minutes });
    }
}

fn start_until(window: &MainWindow, text: &str, start: &impl Fn(Mode)) {
    let state = window.global::<AwakeState>();
    let time = time(text);
    state.set_time_error(if time.is_some() { "" } else { BAD_TIME }.into());
    if let Some(time) = time {
        start(Mode::Until { time });
    }
}

fn minutes(text: &str) -> Option<u16> {
    text.trim()
        .parse()
        .ok()
        .filter(|minutes| Awake::DURATION_MINUTES.contains(minutes))
}

/// `HH:MM`, or `H:MM`.
fn time(text: &str) -> Option<TimeOfDay> {
    let text = text.trim();
    match text.find(':') {
        Some(1) => format!("0{text}").parse().ok(),
        _ => text.parse().ok(),
    }
}

/// Follows the window: winit sizes a minimized window 0 by 0, so no polling is needed.
pub(crate) fn window_resized(window: &MainWindow, width: u32, height: u32) {
    window
        .global::<AwakeState>()
        .set_minimized(width == 0 && height == 0);
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings, awake: &awake::Shared) {
    show(window, &settings.awake, &awake.view());
}

fn show(window: &MainWindow, settings: &Awake, view: &awake::View) {
    let state = window.global::<AwakeState>();
    state.set_mode(match view.mode {
        Mode::Off => 0,
        Mode::Indefinite => 1,
        Mode::For { .. } => DURATION,
        Mode::Until { .. } => 3,
    });
    state.set_status(view.line.as_str().into());
    state.set_counting(view.counting);
    state.set_keep_screen_on(settings.keep_screen_on);
    // a field follows its stored value only when that changes
    let minutes = SharedString::from(settings.duration_minutes.to_string());
    if minutes != state.get_stored_minutes() {
        state.set_stored_minutes(minutes.clone());
        state.set_custom_draft(minutes);
        state.set_custom_error(SharedString::new());
        if PRESETS.contains(&settings.duration_minutes) {
            state.set_custom_chosen(false);
        }
    }
    let until = SharedString::from(settings.until_time.to_string());
    if until != state.get_stored_time() {
        state.set_stored_time(until.clone());
        state.set_time_draft(until);
        state.set_time_error(SharedString::new());
    }
    state.set_preset(preset(settings.duration_minutes, state.get_custom_chosen()));
}

fn preset(minutes: u16, custom_chosen: bool) -> i32 {
    let at = PRESETS.iter().position(|preset| *preset == minutes);
    match at.and_then(|at| i32::try_from(at).ok()) {
        Some(at) if !custom_chosen => at,
        _ => CUSTOM,
    }
}

#[cfg(test)]
mod tests;
