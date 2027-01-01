//! Connects the callbacks of the window to the state behind it.

use std::rc::{Rc, Weak};
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::event::WindowEvent as NativeEvent;
use slint::{CloseRequestResponse, ComponentHandle, Timer};

use super::{Inner, later, time, units};

/// Upgrades and guards a callback of the window.
#[derive(Clone)]
pub(super) struct Run(pub(super) Weak<Inner>);

impl Run {
    pub(super) fn run(&self, work: impl FnOnce(&Rc<Inner>)) {
        let Some(inner) = self.0.upgrade() else {
            return;
        };
        let mut work = Some(work);
        let guard = inner.services.context.clone();
        guard.guard(|| {
            if let Some(work) = work.take() {
                work(&inner);
            }
        });
    }
}

impl Inner {
    pub(super) fn wire(self: &Rc<Self>) {
        let run = Run(Rc::downgrade(self));
        self.wire_window(&run);
        units::wire(&self.ui, &run);
        time::wire(&self.ui, &run);
    }

    fn wire_window(&self, run: &Run) {
        let ui = &self.ui;
        let r = run.clone();
        ui.on_tab_requested(move |tab, on_strip| r.run(|w| w.set_tab(tab, on_strip)));
        let r = run.clone();
        ui.on_minute(move || r.run(|w| w.tick()));
        let r = run.clone();
        ui.on_dismiss(move || r.run(|w| w.dismiss()));
        let r = run.clone();
        ui.on_toast_used(move || {
            r.run(|w| {
                w.clear_toast();
                if let Some(zones) = w.zones.borrow_mut().as_mut() {
                    zones.toast_action();
                }
            });
        });
        let r = run.clone();
        ui.on_toast_expired(move || r.run(|w| w.clear_toast()));
        let r = run.clone();
        ui.on_settings_requested(move || r.run(|w| w.open_tool_settings()));
        let close = self.services.close.clone();
        ui.window().on_close_requested(move || {
            later(close.clone());
            // hidden when it is dropped, while it still has the keyboard to give back
            CloseRequestResponse::KeepWindowShown
        });
        let r = run.clone();
        ui.window().on_winit_window_event(move |_, event| {
            if matches!(
                event,
                NativeEvent::Resized(_) | NativeEvent::Focused(_) | NativeEvent::Occluded(_)
            ) {
                // Slint updates `is_minimized` after this callback
                let r = r.clone();
                Timer::single_shot(Duration::ZERO, move || {
                    r.run(|w| w.visibility_changed());
                });
            }
            slint::winit_030::EventResult::Propagate
        });
    }
}
