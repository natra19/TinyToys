//! Data and callbacks of the FPS group in `ui/pages/performance-fps.slint`.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use performance::fps::{CaptureStatus, Fps, FpsSnapshot, Problem};
use slint::ComponentHandle;
use tt_core::perf::fps::FpsAccess;

use crate::app::App;
use crate::ui::{MainWindow, PerformanceState};

const START_FAILED: &str = "Couldn't start FPS capture.";
const STOPPED: &str = "FPS capture stopped.";

pub(super) fn wire(window: &MainWindow, app: &Rc<App>) {
    let fps = app.shared.performance.fps().clone();
    let weak = Rc::downgrade(app);
    fps.set_saver(move |flag| save(&weak, flag));
    let weak = window.as_weak();
    fps.show_on(move |snapshot| {
        if let Some(window) = weak.upgrade() {
            show(&window, snapshot);
        }
    });
    wire_actions(window, &fps);
}

fn wire_actions(window: &MainWindow, fps: &Fps) {
    let state = window.global::<PerformanceState>();
    let access = fps.clone();
    state.on_fps_check(move || access.check());
    // the settings window owns the Windows prompt
    let owner = |window: &slint::Weak<MainWindow>| {
        window
            .upgrade()
            .and_then(|window| crate::window::native_handle(window.window()))
    };
    let (access, weak) = (fps.clone(), window.as_weak());
    state.on_fps_turn_on(move || access.turn_on(owner(&weak)));
    let (access, weak) = (fps.clone(), window.as_weak());
    state.on_fps_remove(move || access.remove(owner(&weak)));
    let (access, weak) = (fps.clone(), window.as_weak());
    state.on_fps_retry(move || access.try_again(owner(&weak)));
}

/// Writes the flag; true only if it is on disk.
fn save(app: &Weak<App>, flag: bool) -> bool {
    let Some(app) = app.upgrade() else {
        return false;
    };
    let saved = Rc::new(Cell::new(false));
    let result = saved.clone();
    // runs at once unless the controller is busy; then it counts as not saved
    app.change(move |controller| {
        controller.edit(|settings| settings.performance.fps_added_by_app = flag);
        result.set(controller.prefs.error().is_none());
    });
    saved.get()
}

pub(super) fn refresh(window: &MainWindow, added_by_app: bool, fps: &Fps) {
    fps.stored(added_by_app);
    show(window, fps.snapshot());
}

/// The number of the state in `PerformanceState.fps-view`.
fn view(snapshot: FpsSnapshot) -> i32 {
    match snapshot.problem {
        Some(Problem::Unread) => return 10,
        Some(Problem::NotSaved) => return 11,
        None => {}
    }
    match snapshot.access {
        None | Some(FpsAccess::Waiting | FpsAccess::Removing) => 0,
        Some(FpsAccess::Off) => 1,
        Some(FpsAccess::Refused) => 2,
        Some(FpsAccess::SignOutNeeded) => 3,
        Some(FpsAccess::Active) if snapshot.capture == Some(CaptureStatus::NoGame) => 5,
        Some(FpsAccess::Active) => 4,
        Some(FpsAccess::Blocked) => 6,
        Some(FpsAccess::AlreadyHad) => 7,
        Some(FpsAccess::RemovedUntilSignOut) => 8,
        // in an MSIX package it is the version, not the account, that cannot
        Some(FpsAccess::Unsupported) if tt_win::package::has_identity() => 12,
        Some(FpsAccess::Unsupported) => 9,
    }
}

fn message(snapshot: FpsSnapshot) -> &'static str {
    match snapshot.capture {
        Some(CaptureStatus::StartFailed) if snapshot.usable => START_FAILED,
        Some(CaptureStatus::Stopped) if snapshot.usable => STOPPED,
        _ => "",
    }
}

fn show(window: &MainWindow, snapshot: FpsSnapshot) {
    let state = window.global::<PerformanceState>();
    state.set_fps_view(view(snapshot));
    state.set_fps_added(snapshot.added_by_app);
    state.set_fps_message(message(snapshot).into());
}

#[cfg(test)]
mod tests;
