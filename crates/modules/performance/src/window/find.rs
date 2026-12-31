//! Find window (drag, or a countdown from the keyboard) and showing a process on Processes,
//! also for the other tools that point at one.

use std::time::Duration;

use slint::{ComponentHandle, TimerMode};
use tt_core::perf::ProcessIdentity;
use tt_core::settings::PerformanceTab;
use tt_win::window_at::Picked;

use super::{Inner, native};
use crate::list::{Filter, RowId, Scope};
use crate::ui::{FindState, ProcData};

const COUNTDOWN: u8 = 5;
const TICK: Duration = Duration::from_secs(1);
const NO_WINDOW: &str = "No window there.";
const GHOST: &str = "That window is not responding. Look for \"Not responding\" in the list.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Finding {
    #[default]
    Idle,
    Dragging,
    /// Seconds left.
    Counting(u8),
}

/// What a picked window means.
#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Show(u32),
    /// The Performance window itself: nothing happens.
    Own,
    Ghost,
    Nothing,
}

fn outcome(picked: Picked, own: Option<isize>) -> Outcome {
    match picked {
        Picked::Window { window, .. } if own == Some(window) => Outcome::Own,
        Picked::Window { pid, .. } => Outcome::Show(pid),
        Picked::Ghost => Outcome::Ghost,
        Picked::Nothing => Outcome::Nothing,
    }
}

/// A process to show as soon as a list has it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    Identity(ProcessIdentity),
    Pid(u32),
}

impl Inner {
    fn set_finding(&self, finding: Finding) {
        self.state.borrow_mut().finding = finding;
        let data = self.ui.global::<ProcData<'_>>();
        let (state, hint) = match finding {
            Finding::Idle => (FindState::Idle, ""),
            Finding::Dragging => (FindState::Dragging, "Release over a window. Esc cancels."),
            Finding::Counting(_) => (FindState::Counting, "Esc cancels."),
        };
        data.set_find_state(state);
        data.set_find_hint(hint.into());
        if let Finding::Counting(left) = finding {
            data.set_find_text(format!("Switch to the window… {left}").into());
        }
    }

    pub(super) fn find_pressed(&self) {
        if self.state.borrow().finding == Finding::Idle {
            self.set_finding(Finding::Dragging);
        }
    }

    pub(super) fn find_released(&self) {
        if self.state.borrow().finding != Finding::Dragging {
            return;
        }
        self.set_finding(Finding::Idle);
        let picked = self.services.engine.pick_at_pointer();
        self.picked(picked, false);
    }

    /// The button lost the press without a release over anything.
    pub(super) fn drag_lost(&self) {
        if self.state.borrow().finding == Finding::Dragging {
            self.set_finding(Finding::Idle);
        }
    }

    pub(super) fn start_countdown(&self) {
        if self.state.borrow().finding != Finding::Idle {
            return;
        }
        self.set_finding(Finding::Counting(COUNTDOWN));
        let me = self.me.clone();
        self.find_timer.start(TimerMode::Repeated, TICK, move || {
            Self::guarded(&me, |i| i.count_down());
        });
    }

    fn count_down(&self) {
        let Finding::Counting(left) = self.state.borrow().finding else {
            self.find_timer.stop();
            return;
        };
        if left > 1 {
            self.set_finding(Finding::Counting(left - 1));
            return;
        }
        self.cancel_find();
        let picked = self.services.engine.pick_in_front();
        self.picked(picked, true);
    }

    /// Returns whether something was going on.
    pub(super) fn cancel_find(&self) -> bool {
        if self.state.borrow().finding == Finding::Idle {
            return false;
        }
        self.find_timer.stop();
        self.set_finding(Finding::Idle);
        true
    }

    fn picked(&self, picked: Picked, come_forward: bool) {
        match outcome(picked, native::handle(self.ui.window())) {
            Outcome::Show(pid) => {
                // Windows may refuse; the row is then selected for when the user returns
                if come_forward {
                    native::activate(self.ui.window());
                }
                self.reveal_process(Wanted::Pid(pid));
            }
            Outcome::Ghost => self.toast(GHOST),
            Outcome::Nothing => self.toast(NO_WINDOW),
            Outcome::Own => {}
        }
    }

    /// Selects the process on Processes: filter cleared, scope All, its group open.
    pub(super) fn reveal_process(&self, wanted: Wanted) {
        self.set_tab(PerformanceTab::Processes);
        if self.show_process(wanted) {
            return;
        }
        if self.state.borrow().view.paused {
            self.gone();
            return;
        }
        // the list may be older than the process
        self.state.borrow_mut().wanted = Some(wanted);
        self.services.engine.sample_now();
    }

    /// The next list after `reveal_process` did not find it.
    pub(super) fn resolve_wanted(&self) {
        let wanted = {
            let mut state = self.state.borrow_mut();
            if state.view.tab != PerformanceTab::Processes {
                return;
            }
            state.wanted.take()
        };
        if let Some(wanted) = wanted
            && !self.show_process(wanted)
        {
            self.gone();
        }
    }

    fn show_process(&self, wanted: Wanted) -> bool {
        let identity = {
            let state = self.state.borrow();
            state.procs.current.as_ref().and_then(|current| {
                let mut all = current.list.processes.iter().map(|p| p.identity);
                all.find(|identity| match wanted {
                    Wanted::Identity(wanted) => *identity == wanted,
                    Wanted::Pid(pid) => identity.pid == pid,
                })
            })
        };
        let Some(identity) = identity else {
            return false;
        };
        {
            let mut state = self.state.borrow_mut();
            state.wanted = None;
            state.procs.chosen.set_filter(Filter {
                text: String::new(),
                scope: Scope::All,
            });
            state.procs.chosen.select(Some(RowId::Process(identity)));
        }
        let data = self.ui.global::<ProcData<'_>>();
        data.set_filter(Default::default());
        self.render();
        if let Some(row) = self.selected_index() {
            data.set_reveal_row(row);
            data.set_reveal_wanted(true);
            data.set_reveal_serial(data.get_reveal_serial() + 1);
        }
        self.follow_selection();
        self.focus_list();
        true
    }
}

#[cfg(test)]
mod tests;
