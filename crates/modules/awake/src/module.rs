//! The [`Module`] the app drives, and the handle the settings page uses.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::Duration;

use tt_core::awake::{Mode, Now, Plan};
use tt_core::settings::{Awake, AwakeMode};
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use live::{Alarm, Held, Hold};

#[cfg(not(test))]
use crate::live;
#[cfg(test)]
use tests::live;

const NOT_AWAKE: &str = "Couldn't keep the computer awake.";
const NO_SCREEN: &str = "Couldn't keep the screen on.";
const ENDED: &str = "Awake ended";
const TOGGLE: &str = "awake-toggle";
/// The shortest wait after a timer that fired early.
const MINIMUM_WAIT: Duration = Duration::from_millis(20);

/// Runs `read` with both clocks of this moment.
fn at_now<T>(read: impl FnOnce(Now<'_>) -> T) -> T {
    read(Now {
        boot_ms: live::boot_ms(),
        utc: live::utc(),
        local: &live::local,
    })
}

/// Whether a refused screen request is told: only after something the user did.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Screen {
    Report,
    Quiet,
}

/// What the settings page shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct View {
    pub mode: Mode,
    /// The status line, with the time left to the second.
    pub line: String,
    /// The line changes as time passes.
    pub counting: bool,
}

struct State {
    plan: Plan,
    /// Present exactly while the plan is not off.
    held: Option<Held>,
    /// As last applied.
    settings: Awake,
}

struct Running {
    context: ModuleContext,
    state: RefCell<State>,
    alarm: Alarm,
    /// For the alarm to find its way back.
    weak: Weak<Running>,
}

impl Running {
    /// Switches to `mode`, counting from now.
    fn select(&self, mode: Mode) {
        if mode == Mode::Off {
            self.turn_off();
        } else {
            match at_now(|now| Plan::start(mode, now)) {
                Some(plan) => self.hold(plan, Screen::Report),
                None => self.give_up(),
            }
            self.remember(mode);
        }
        self.context.refresh_status();
    }

    /// Replaces the request and waits for the end of `plan`.
    fn hold(&self, plan: Plan, refused: Screen) {
        let screen = self.state.borrow().settings.keep_screen_on;
        let held = match live::hold(screen) {
            Hold::Full(held) => held,
            Hold::NoScreen(held) => {
                if refused == Screen::Report {
                    self.context.show_notice(NO_SCREEN);
                }
                held
            }
            Hold::Failed => return self.give_up(),
        };
        let mut state = self.state.borrow_mut();
        state.plan = plan;
        // the old request goes only now, so that nothing is missing in between
        state.held = Some(held);
        drop(state);
        self.wait();
    }

    fn give_up(&self) {
        self.turn_off();
        self.context.show_notice(NOT_AWAKE);
    }

    fn turn_off(&self) {
        let mut state = self.state.borrow_mut();
        state.held = None;
        state.plan = Plan::OFF;
        drop(state);
        self.alarm.cancel();
    }

    /// Sets the one timer for the end of the plan.
    fn wait(&self) {
        let plan = self.state.borrow().plan;
        let Some(left) = at_now(|now| plan.remaining(now)) else {
            return self.alarm.cancel();
        };
        let weak = self.weak.clone();
        self.alarm.set(left.max(MINIMUM_WAIT), move || {
            if let Some(running) = weak.upgrade() {
                running.context.guard(|| running.check());
            }
        });
    }

    /// Ends an expired mode; otherwise waits again, as after a timer that fired early or a
    /// change of the clock.
    fn check(&self) {
        let plan = self.state.borrow().plan;
        if !at_now(|now| plan.expired(now)) {
            return self.wait();
        }
        // released first: the notice says what has happened
        self.turn_off();
        self.context.show_notice(ENDED);
        self.context.refresh_status();
    }

    fn resume(&self) {
        let plan = self.state.borrow().plan;
        if plan.mode != Mode::Off && !at_now(|now| plan.expired(now)) {
            // sleeping ends power requests
            self.hold(plan, Screen::Quiet);
            self.context.refresh_status();
        } else {
            self.check();
        }
    }

    fn apply(&self, settings: &Awake) {
        let screen_changed = {
            let mut state = self.state.borrow_mut();
            let changed = state.settings.keep_screen_on != settings.keep_screen_on;
            state.settings = settings.clone();
            changed && state.held.is_some()
        };
        if screen_changed {
            // same plan: the end stays
            let plan = self.state.borrow().plan;
            self.hold(plan, Screen::Report);
            self.context.refresh_status();
        }
    }

    /// The last choices; the active mode itself is never stored.
    fn remember(&self, mode: Mode) {
        self.context.edit_settings(move |settings| {
            let awake = &mut settings.awake;
            match mode {
                Mode::Off => {}
                Mode::Indefinite => awake.last_mode = AwakeMode::Indefinite,
                Mode::For { minutes } => {
                    awake.last_mode = AwakeMode::Duration;
                    awake.duration_minutes = minutes;
                }
                Mode::Until { time } => {
                    awake.last_mode = AwakeMode::Until;
                    awake.until_time = time;
                }
            }
        });
    }

    fn toggle(&self) {
        let state = self.state.borrow();
        let settings = &state.settings;
        let mode = match (state.plan.mode, settings.last_mode) {
            (Mode::Off, AwakeMode::Indefinite) => Mode::Indefinite,
            (Mode::Off, AwakeMode::Duration) => Mode::For {
                minutes: settings.duration_minutes,
            },
            (Mode::Off, AwakeMode::Until) => Mode::Until {
                time: settings.until_time,
            },
            _ => Mode::Off,
        };
        drop(state);
        self.select(mode);
    }

    fn plan(&self) -> Plan {
        self.state.borrow().plan
    }
}

/// What the settings page and the module share.
#[derive(Default)]
pub struct Shared {
    running: RefCell<Option<Rc<Running>>>,
}

impl Shared {
    fn current(&self) -> Option<Rc<Running>> {
        self.running.borrow().clone()
    }

    /// Switches the mode; nothing happens while the tool is off.
    pub fn choose(&self, mode: Mode) {
        if let Some(running) = self.current() {
            running.context.guard(|| running.select(mode));
        }
    }

    pub fn view(&self) -> View {
        let plan = self.current().map_or(Plan::OFF, |running| running.plan());
        View {
            mode: plan.mode,
            line: at_now(|now| plan.countdown(now)),
            counting: plan.end.is_some(),
        }
    }
}

/// The Awake tool.
pub struct AwakeModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
}

impl AwakeModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self { bindings, shared }
    }

    fn plan(&self) -> Plan {
        self.shared
            .current()
            .map_or(Plan::OFF, |running| running.plan())
    }
}

impl Module for AwakeModule {
    fn id(&self) -> ModuleId {
        ModuleId::Awake
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    /// Always starts off: a restart never keeps a laptop awake unasked.
    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        let running = Rc::new_cyclic(|weak| Running {
            context,
            state: RefCell::new(State {
                plan: Plan::OFF,
                held: None,
                settings: settings.awake.clone(),
            }),
            alarm: Alarm::default(),
            weak: weak.clone(),
        });
        *self.shared.running.borrow_mut() = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let running = self.shared.running.borrow_mut().take();
        if let Some(running) = running {
            running.turn_off();
        }
    }

    fn on_action(&mut self, action: &str) {
        let Some(running) = self.shared.current() else {
            return;
        };
        match action {
            TOGGLE => running.toggle(),
            _ => tracing::warn!("unknown action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        if let Some(running) = self.shared.current() {
            running.apply(&settings.awake);
        }
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        let Some(running) = self.shared.current() else {
            return;
        };
        match event {
            SystemEvent::Resumed => running.resume(),
            SystemEvent::TimeChanged => {
                running.check();
                // the times shown are local ones
                running.context.refresh_status();
            }
            SystemEvent::DisplayChanged | SystemEvent::SettingsChanged => {}
        }
    }

    fn status(&self) -> String {
        let plan = self.plan();
        at_now(|now| plan.status(now))
    }

    fn tray_tooltip(&self) -> Option<String> {
        let plan = self.plan();
        at_now(|now| plan.tooltip(now))
    }

    fn is_active(&self) -> bool {
        self.plan().mode != Mode::Off
    }
}

#[cfg(test)]
mod tests;
