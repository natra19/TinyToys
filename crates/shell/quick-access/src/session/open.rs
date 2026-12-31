//! Opening an item: tool actions, launching, switching to a running window, and the cards.

use std::time::Duration;

use slint::{ComponentHandle, Timer};
use tt_core::ModuleId;
use tt_core::quick_access::text;
use tt_core::quick_access::{BoardSlot, ItemRef, Target, ToolAction};
use tt_win::shell_items::{LaunchFailure, ShellTarget};

use super::{Close, Session};
use crate::desktop::RunningWindow;
use crate::host::ToolState;
use crate::state::{Card, Sel};
use crate::ui::Qa;

/// A launch may take this long with the popup still open.
const LAUNCH_LIMIT: Duration = Duration::from_millis(500);

/// The launch that is pending.
pub(super) struct Launch {
    ticket: u64,
    /// The pin, when the target is one.
    at: Option<ItemRef>,
    name: String,
    target: ShellTarget,
    /// Closes the popup when the answer takes too long; stops when this is dropped.
    _limit: Timer,
}

fn item_id(at: ItemRef) -> String {
    format!("qa-item-{}-{}", at.group, at.item)
}

/// What opening the selected item means now.
enum Plan {
    Run(ToolAction),
    ToolOff(ModuleId),
    Missing,
    Switch(RunningWindow),
    Choose(Vec<RunningWindow>),
    Launch(ShellTarget),
}

impl Session {
    pub(crate) fn awaits(&self, ticket: u64) -> bool {
        self.launching
            .borrow()
            .as_ref()
            .is_some_and(|launch| launch.ticket == ticket)
    }

    /// Enter or a click on the selection. `new` starts another one of a running app.
    pub(super) fn open_selected(&self, new: bool) {
        // repeated Enter while a launch is pending, or while an action is on its way
        if self.closed.get() || self.launching.borrow().is_some() || self.leaving.get() {
            return;
        }
        if let Some(action) = self.rail_action() {
            let id = format!("qa-rail-{}", action.id());
            return self.run_action(id, action);
        }
        let selected = self
            .state
            .borrow()
            .as_ref()
            .and_then(|s| s.selected.clone());
        match selected {
            Some(Sel::Slot(BoardSlot::Folder(group))) => self.open_folder(group),
            Some(Sel::Slot(BoardSlot::Pin(at))) => {
                let Some(plan) = self.plan(at, new) else {
                    return;
                };
                self.follow(Some(at), self.name_of(at), item_id(at), plan);
            }
            Some(Sel::App(id)) => self.open_app(&id, new),
            None => {}
        }
    }

    fn open_app(&self, app_id: &str, new: bool) {
        let target = ShellTarget::App(app_id.to_owned());
        let (name, windows) = {
            let state = self.state.borrow();
            let Some(state) = state.as_ref() else {
                return;
            };
            let exe = state.app_exe(app_id);
            let windows = state.windows_of(&target, exe.as_deref());
            (state.app_name(app_id), windows)
        };
        let plan = match windows.as_slice() {
            _ if new => Plan::Launch(target),
            [window] => Plan::Switch(window.clone()),
            [_, _, ..] => Plan::Choose(windows),
            [] => Plan::Launch(target),
        };
        self.follow(None, name, String::new(), plan);
    }

    fn follow(&self, at: Option<ItemRef>, name: String, id: String, plan: Plan) {
        match (plan, at) {
            (Plan::Run(action), _) => self.run_action(id, action),
            (Plan::ToolOff(module), Some(at)) => self.show_card(Card::ToolOff { at, module }),
            (Plan::Missing, Some(at)) => self.show_card(Card::Missing { at }),
            (Plan::Switch(window), _) => self.switch_to(&name, &window),
            (Plan::Choose(windows), at) => {
                let target = self.state.borrow().as_ref().and_then(|state| match at {
                    Some(at) => state.shell_target(&state.item(at)?.target),
                    None => match &state.selected {
                        Some(Sel::App(id)) => Some(ShellTarget::App(id.clone())),
                        _ => None,
                    },
                });
                if let Some(target) = target {
                    self.show_card(Card::Windows {
                        name,
                        target,
                        at,
                        windows,
                    });
                }
            }
            (Plan::Launch(target), at) => self.launch(at, name, id, target),
            (Plan::ToolOff(_) | Plan::Missing, None) => {}
        }
    }

    #[cfg(test)]
    pub(crate) fn open_selected_for_test(&self) {
        self.open_selected(false);
    }

    fn plan(&self, at: ItemRef, new: bool) -> Option<Plan> {
        let state = self.state.borrow();
        let state = state.as_ref()?;
        let item = state.item(at)?;
        if let Target::Action(action) = item.target {
            return Some(match state.tool(action.module()) {
                ToolState::On => Plan::Run(action),
                ToolState::Off | ToolState::Absent | ToolState::Failed => {
                    Plan::ToolOff(action.module())
                }
            });
        }
        let target = state.shell_target(&item.target)?;
        if state.missing.contains(&target) {
            return Some(Plan::Missing);
        }
        let windows = state.running.get(&target).filter(|_| !new);
        Some(match windows.map(Vec::as_slice) {
            Some([window]) => Plan::Switch(window.clone()),
            Some(windows @ [_, _, ..]) => Plan::Choose(windows.to_vec()),
            Some([]) | None => Plan::Launch(target),
        })
    }

    /// The tool of the selected rail entry.
    fn rail_action(&self) -> Option<ToolAction> {
        let state = self.state.borrow();
        let state = state.as_ref()?;
        let entries = state.rail_entries();
        state.rail.and_then(|i| entries.get(i)).map(|entry| entry.0)
    }

    fn name_of(&self, at: ItemRef) -> String {
        let state = self.state.borrow();
        let item = state.as_ref().and_then(|state| state.item(at));
        item.map_or_else(String::new, |item| item.display_name().to_owned())
    }

    fn pulse(&self, id: String) {
        self.ui.global::<Qa>().set_pulse_id(id.into());
    }

    /// Closes, gives the focus back, then runs the action on a later turn, as a tray entry
    /// does. The icon pulses first when motion is on.
    fn run_action(&self, id: String, action: ToolAction) {
        self.leaving.set(true);
        self.pulse(id);
        let qa = self.ui.global::<Qa>();
        // the pulse, then the fade: the popup is off the screen when the action runs
        let (wait, fade) = if qa.get_motion() {
            (Duration::from_millis(90), Duration::from_millis(80))
        } else {
            (Duration::ZERO, Duration::ZERO)
        };
        let this = self.this.clone();
        Timer::single_shot(wait, move || {
            let Some(session) = this.upgrade() else {
                return;
            };
            session.contained(|| {
                let Some(inner) = session.inner.upgrade() else {
                    return;
                };
                if session.closed.get() {
                    return;
                }
                session.close(Close::Restore);
                let host = inner.host.clone();
                Timer::single_shot(fade, move || host.run_action(action));
            });
        });
    }

    fn launch(&self, at: Option<ItemRef>, name: String, id: String, target: ShellTarget) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        self.pulse(id);
        self.error_cleared();
        let ticket = inner.next_serial();
        let limit = Timer::default();
        let this = self.this.clone();
        limit.start(slint::TimerMode::SingleShot, LAUNCH_LIMIT, move || {
            if let Some(session) = this.upgrade() {
                session.contained(|| session.close_popup_keeping());
            }
        });
        *self.launching.borrow_mut() = Some(Launch {
            ticket,
            at,
            name: name.clone(),
            target: target.clone(),
            _limit: limit,
        });
        let relay = inner.relay();
        let launched = target.clone();
        inner.desktop.launch(
            target,
            Box::new(move |result| {
                relay(Box::new(move |inner| {
                    if result.is_ok() {
                        inner.record(&launched);
                    }
                    inner.launched(ticket, &name, result);
                }));
            }),
        );
    }

    /// The pending launch answered in time.
    pub(crate) fn launched(&self, result: Result<(), LaunchFailure>) {
        let Some(launch) = self.launching.borrow_mut().take() else {
            return;
        };
        self.ui.global::<Qa>().set_pulse_id("".into());
        match result {
            Ok(()) => self.close(Close::Keep),
            Err(LaunchFailure::Cancelled) => {}
            Err(LaunchFailure::NotFound) => {
                self.change(|state| {
                    state.missing.insert(launch.target.clone());
                });
                match launch.at {
                    Some(at) => self.show_card(Card::Missing { at }),
                    None => self.show_error(text::missing_title(&launch.name)),
                }
            }
            Err(LaunchFailure::Failed(error)) => {
                self.show_error(text::launch_failed(&launch.name, error));
            }
        }
    }

    fn switch_to(&self, name: &str, window: &RunningWindow) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        self.leaving.set(true);
        let switched = inner.desktop.switch_to(window.id, window.pid);
        if switched {
            return self.close(Close::Keep);
        }
        self.leaving.set(false);
        self.show_error(text::switch_failed(name));
        self.close_card();
    }

    fn show_card(&self, card: Card) {
        self.change(|state| state.card = Some(card));
    }

    pub(super) fn close_card(&self) {
        self.change(|state| state.card = None);
        self.refocus();
    }

    pub(super) fn card_primary(&self) {
        let card = self
            .state
            .borrow()
            .as_ref()
            .and_then(|state| state.card.clone());
        let Some(card) = card else {
            return;
        };
        if self.confirmed(&card) {
            return;
        }
        match card {
            Card::ToolOff { module, .. } => {
                let Some(inner) = self.inner.upgrade() else {
                    return;
                };
                self.close(Close::Keep);
                inner.host.open_tool_page(module);
            }
            Card::Missing { at } => self.locate(at),
            Card::Windows {
                name, target, at, ..
            } => {
                self.close_card();
                self.launch(at, name, at.map(item_id).unwrap_or_default(), target);
            }
            Card::DeleteFolder { .. } | Card::ClearRecent | Card::TurnOffRecent => {}
        }
    }

    pub(super) fn card_window(&self, index: usize) {
        let chosen = self
            .state
            .borrow()
            .as_ref()
            .and_then(|state| match &state.card {
                Some(Card::Windows { name, windows, .. }) => {
                    Some((name.clone(), windows.get(index)?.clone()))
                }
                _ => None,
            });
        if let Some((name, window)) = chosen {
            self.switch_to(&name, &window);
        }
    }
}
