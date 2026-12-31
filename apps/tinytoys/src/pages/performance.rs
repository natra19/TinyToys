//! Data and callbacks of the group in `ui/pages/performance.slint`.

use std::rc::Rc;

use performance::Shared;
use slint::ComponentHandle;
use tt_core::Settings;
use tt_core::settings::{Performance, UpdateSeconds};

use crate::app::App;
use crate::ui::{MainWindow, PerformanceState};

mod fps;
mod history;
mod overlay;

/// In the order of the choices.
const INTERVALS: [UpdateSeconds; 3] = [UpdateSeconds::One, UpdateSeconds::Two, UpdateSeconds::Five];

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let shared = app.shared.performance.clone();
    window
        .global::<PerformanceState>()
        .on_open(move || shared.open());
    let weak = Rc::downgrade(app);
    let save = move |change: Change| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| {
                controller.cancel_recording();
                controller.edit(|settings| change(&mut settings.performance));
            });
        }
    };
    wire_choices(window, save.clone());
    fps::wire(window, app);
    history::wire(window, app.shared.performance.clone(), save.clone());
    overlay::wire(window, app.shared.performance.clone(), save);
}

type Change = Box<dyn FnOnce(&mut Performance)>;

/// A choice out of the list's range changes nothing.
fn wire_choices(window: &MainWindow, save: impl Fn(Change) + Clone + 'static) {
    let state = window.global::<PerformanceState>();
    let interval = save.clone();
    state.on_choose_interval(move |at| {
        let chosen = usize::try_from(at).ok().and_then(|at| INTERVALS.get(at));
        if let Some(&value) = chosen {
            interval(Box::new(move |settings| settings.update_seconds = value));
        }
    });
    let group = save.clone();
    state.on_set_group_by_app(move |on| {
        group(Box::new(move |settings| settings.group_by_app = on));
    });
    let thermal = save.clone();
    state.on_set_thermal_zones(move |on| {
        thermal(Box::new(move |settings| {
            settings.firmware_thermal_zones = on
        }));
    });
    state.on_set_vendor_disks(move |on| {
        save(Box::new(move |settings| settings.vendor_disk_queries = on));
    });
}

pub(crate) fn refresh(window: &MainWindow, settings: &Settings, shared: &Shared) {
    let state = window.global::<PerformanceState>();
    let settings = &settings.performance;
    let at = INTERVALS
        .iter()
        .position(|value| *value == settings.update_seconds);
    state.set_interval(at.and_then(|at| i32::try_from(at).ok()).unwrap_or_default());
    state.set_group_by_app(settings.group_by_app);
    state.set_thermal_zones(settings.firmware_thermal_zones);
    state.set_vendor_disks(settings.vendor_disk_queries);
    overlay::refresh(window, &settings.overlay, shared);
    fps::refresh(window, settings.fps_added_by_app, shared.fps());
    history::refresh(
        window,
        settings.record_history,
        settings.history_days,
        shared.history_save_failed(),
    );
}

#[cfg(test)]
mod tests;
