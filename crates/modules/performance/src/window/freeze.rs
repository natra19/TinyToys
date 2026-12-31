//! Hold Ctrl to freeze, and the samples that arrive: while the window is active and Ctrl is
//! held without Alt they are kept, and applied when it is released.

use std::collections::VecDeque;

use slint::ComponentHandle;
use tt_core::perf::PerfSample;
use tt_core::settings::PerformanceTab;

use super::Inner;
use crate::demand::WindowState;
use crate::ui::PerfData;

/// Samples kept while frozen: more than the graphs cover at any interval.
const MOST_HELD: usize = 128;

#[derive(Default)]
pub(crate) struct Freeze {
    control: bool,
    /// AltGr is Ctrl+Alt, which does not freeze.
    alt: bool,
    unfocused: bool,
    held: VecDeque<PerfSample>,
}

impl Freeze {
    pub(crate) fn frozen(&self) -> bool {
        self.control && !self.alt && !self.unfocused
    }

    pub(crate) fn modifiers(&mut self, control: bool, alt: bool) {
        self.control = control;
        self.alt = alt;
    }

    /// Without focus no release is heard, so the keys count as up.
    pub(crate) fn focused(&mut self, focused: bool) {
        self.unfocused = !focused;
        if !focused {
            self.release();
        }
    }

    pub(crate) fn release(&mut self) {
        self.control = false;
        self.alt = false;
    }

    fn hold(&mut self, sample: PerfSample) {
        self.held.push_back(sample);
        if self.held.len() > MOST_HELD {
            self.held.pop_front();
        }
        // only the graphs want every sample; lists want the newest two, for the rates
        if let Some(at) = self.held.len().checked_sub(3) {
            let old = &mut self.held[at];
            old.processes = None;
            old.connections = None;
        }
    }

    /// Drops what waits: a pause keeps the view that is shown.
    pub(crate) fn discard(&mut self) {
        self.held.clear();
    }
}

impl Inner {
    /// Changes the keys or the focus and applies what waited if that ended a freeze.
    pub(super) fn change_freeze(&self, change: impl FnOnce(&mut Freeze)) {
        let (before, after) = {
            let mut state = self.state.borrow_mut();
            let before = state.freeze.frozen();
            change(&mut state.freeze);
            (before, state.freeze.frozen())
        };
        if before == after {
            return;
        }
        self.ui.global::<PerfData<'_>>().set_frozen(after);
        if !after {
            self.thaw();
        }
    }

    pub(super) fn sample(&self, sample: PerfSample) {
        let frozen = {
            let state = self.state.borrow();
            // a paused or minimized view stays as it was
            if state.view.paused || state.view.window != WindowState::Open {
                return;
            }
            state.freeze.frozen()
        };
        if !frozen {
            let listed = self.apply_sample(sample);
            self.show_applied(listed);
            return;
        }
        // a release that never arrived must not leave the view stuck
        let lost = self.services.engine.control_down() == Some(false);
        self.state.borrow_mut().freeze.hold(sample);
        if lost {
            self.change_freeze(Freeze::release);
        }
    }

    fn thaw(&self) {
        let held = std::mem::take(&mut self.state.borrow_mut().freeze.held);
        let mut listed = false;
        for sample in held {
            listed |= self.apply_sample(sample);
        }
        self.show_applied(listed);
    }

    /// Takes one sample into the state. Returns whether the process list was replaced.
    fn apply_sample(&self, sample: PerfSample) -> bool {
        let mut state = self.state.borrow_mut();
        let connections = sample.connections.is_some();
        if let Some(read) = sample.connections {
            let processes = sample.processes.as_ref().and_then(|p| p.as_ref().ok());
            state.conns.take(read, processes);
        }
        let mut listed = false;
        if let Some(read) = sample.processes {
            // a plain list has no names or icons: it must not replace a full one
            let full = read.as_ref().is_ok_and(|list| !list.facts.is_empty());
            if full || (!connections && state.view.tab == PerformanceTab::Processes) {
                state.procs.take(sample.at, read);
                listed = true;
            }
        }
        if sample.totals.is_some() {
            state.procs.totals = sample.totals;
        }
        state.perf.take(sample.at, sample.devices);
        listed
    }

    fn show_applied(&self, listed: bool) {
        // a device that disappeared moves the selection
        self.apply_demand();
        self.render();
        self.drop_gone_menu();
        if listed {
            self.resolve_wanted();
        }
    }
}
