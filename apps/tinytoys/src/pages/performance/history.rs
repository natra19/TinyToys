//! Data and callbacks of the History group in `ui/pages/performance-history.slint`.

use std::rc::Rc;

use performance::Shared;
use performance::format::bytes;
use slint::{ComponentHandle, Weak};
use tt_core::settings::HistoryDays;

use super::Change;
use crate::ui::{MainWindow, PerformanceState};

/// In the order of the choices.
const DAYS: [HistoryDays; 3] = [HistoryDays::One, HistoryDays::Seven, HistoryDays::Thirty];
const CLEARED: &str = "History cleared";
const NOT_CLEARED: &str = "Couldn't delete some history files.";

pub(super) fn wire(
    window: &MainWindow,
    shared: Rc<Shared>,
    save: impl Fn(Change) + Clone + 'static,
) {
    let state = window.global::<PerformanceState>();
    let (module, weak) = (shared.clone(), window.as_weak());
    state.on_history_opened(move || {
        if let Some(window) = weak.upgrade() {
            // said about an earlier visit
            window
                .global::<PerformanceState>()
                .set_history_message("".into());
        }
        read_size(&module, weak.clone());
    });
    let weak = window.as_weak();
    state.on_clear_history(move || {
        let weak = weak.clone();
        let module = shared.clone();
        let after = weak.clone();
        module.clear_history(move |done| show_cleared(&after, done));
        // answered after the clear: one thread serves both in order while recording
        read_size(&module, weak);
    });
    wire_choices(window, save);
}

fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<PerformanceState>();
    let record = save.clone();
    state.on_set_record_history(move |on| {
        record(Box::new(move |settings| settings.record_history = on));
    });
    state.on_choose_history_days(move |at| {
        let chosen = usize::try_from(at).ok().and_then(|at| DAYS.get(at));
        if let Some(&days) = chosen {
            save(Box::new(move |settings| settings.history_days = days));
        }
    });
}

fn size_text(size: u64) -> String {
    format!("Using {} on this PC", bytes(size))
}

fn read_size(shared: &Shared, window: Weak<MainWindow>) {
    shared.history_size(move |size| {
        // fails only once the event loop is gone, when nothing is left to show
        drop(window.upgrade_in_event_loop(move |window| {
            window
                .global::<PerformanceState>()
                .set_history_size(size_text(size).into());
        }));
    });
}

/// Runs on a worker thread.
fn show_cleared(window: &Weak<MainWindow>, done: bool) {
    let message = if done { CLEARED } else { NOT_CLEARED };
    drop(window.upgrade_in_event_loop(move |window| {
        let state = window.global::<PerformanceState>();
        state.set_history_message(message.into());
    }));
}

pub(super) fn refresh(window: &MainWindow, record: bool, days: HistoryDays, save_failed: bool) {
    let state = window.global::<PerformanceState>();
    state.set_record_history(record);
    let at = DAYS.iter().position(|value| *value == days);
    state.set_history_days(at.and_then(|at| i32::try_from(at).ok()).unwrap_or(1));
    state.set_history_failed(save_failed);
}

#[cfg(test)]
mod tests;
