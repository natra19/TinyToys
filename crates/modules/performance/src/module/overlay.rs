//! The module's side of the overlay: the action, the answers of other threads and what the
//! settings page asks.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use tt_core::perf::PerfSample;
use tt_core::settings::Performance as Stored;

use super::{ACTIVE, Running, Shared, deliver};
use crate::demand::Mailbox;
use crate::fps::{CaptureStatus, Fps};
use crate::overlay::fps::{CaptureReport, PresentMon, Runtime, WindowsHost};
use crate::overlay::runtime::{Controller, SHOW_FAILED};
use crate::overlay::{Metric, OverlayError, OverlayEvent, OverlayReport, demand_for};
use crate::sampler::{Consumer, Order, Sink};

/// The check leaves as soon as its sample arrives, long before a second one would be due.
const CHECK_INTERVAL: Duration = Duration::from_secs(3600);

/// Takes the answer of the availability check of this run to the UI thread.
fn check_sink(run: u64) -> Sink {
    Box::new(move |sample| {
        // fails only once the event loop is gone, when nothing is left to show
        drop(slint::invoke_from_event_loop(move || {
            deliver(run, |running| running.availability_checked(&sample));
        }));
    })
}

/// What the capture reported while the overlay was borrowed.
pub(super) type Reports = Rc<RefCell<Vec<CaptureReport>>>;

/// The frame capture of this run.
pub(super) fn capture_runtime(run: u64, reports: &Reports) -> Runtime {
    let wake = move || {
        deliver(run, |running| {
            running.overlay(|overlay| overlay.fps_wake().map(|()| None));
        });
    };
    let notify = Arc::new(move || {
        // fails only once the event loop is gone, when nothing is left to show
        drop(slint::invoke_from_event_loop(wake));
    });
    let reports = reports.clone();
    Runtime::new(
        Box::new(WindowsHost::new(wake)),
        Box::new(PresentMon),
        notify,
        Box::new(move |report| reports.borrow_mut().push(report)),
    )
}

/// Tells the overlay of the running module about every change of the FPS access.
pub(super) fn watch_access(fps: &Fps) {
    fps.subscribe(|_| {
        if let Some(running) = ACTIVE.with_borrow(std::rc::Weak::upgrade) {
            deliver(running.run, Running::fps_changed);
        }
    });
}

/// Takes the sampler's answers for the overlay of this run to the UI thread.
pub(super) fn overlay_sink(run: u64) -> Sink {
    let mailbox = Arc::new(Mailbox::default());
    Box::new(move |sample| {
        if mailbox.put(sample) {
            let mailbox = mailbox.clone();
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| {
                    if let Some(sample) = mailbox.take() {
                        running.overlay(|overlay| overlay.sample(sample).map(|()| None));
                    }
                });
            }));
        }
    })
}

impl Running {
    /// Runs `work` on the overlay; an error switches it off.
    pub(super) fn overlay(
        &self,
        work: impl FnOnce(&mut Controller) -> Result<Option<&'static str>, OverlayError>,
    ) {
        let (outcome, before, after) = {
            let Ok(mut overlay) = self.overlay.try_borrow_mut() else {
                tracing::warn!("the overlay window reported from inside a call");
                return;
            };
            let before = (overlay.on(), overlay.settings_text());
            let outcome = work(&mut overlay);
            if outcome.is_err() {
                overlay.turn_off();
            }
            (outcome, before, (overlay.on(), overlay.settings_text()))
        };
        match outcome {
            Ok(Some(notice)) => self.context.show_notice(notice),
            Ok(None) => {}
            Err(error) => {
                tracing::error!(%error, "overlay not shown");
                self.context.show_notice(SHOW_FAILED);
            }
        }
        // the tray check item and the settings page
        if before != after {
            self.context.refresh_status();
        }
        // the strip's Overlay toggle, told after the overlay's borrow has ended
        if before.0 != after.0 {
            self.with_window(|window| window.overlay_shown(after.0));
        }
        self.report_capture();
    }

    /// Passes the capture's reports on, with the overlay no longer borrowed: the listeners
    /// look at it.
    pub(super) fn report_capture(&self) {
        let reports = std::mem::take(&mut *self.reports.borrow_mut());
        for report in reports {
            let capture = match report {
                CaptureReport::Idle => None,
                CaptureReport::NoGame => Some(CaptureStatus::NoGame),
                CaptureReport::Capturing => Some(CaptureStatus::Capturing),
                CaptureReport::StartFailed => Some(CaptureStatus::StartFailed),
                CaptureReport::Stopped => Some(CaptureStatus::Stopped),
                CaptureReport::Denied => {
                    self.fps.capture_denied();
                    continue;
                }
            };
            self.fps.set_capture(capture);
        }
    }

    pub(super) fn fps_changed(&self) {
        let access = self.fps.snapshot().into();
        let changed = Cell::new(false);
        self.overlay(|overlay| {
            changed.set(overlay.set_fps_access(access)?);
            Ok(None)
        });
        // the settings page says which metrics can be had
        if changed.get() {
            self.context.refresh_status();
        }
    }

    /// Reads the access, once, for a shown overlay with an FPS metric. Reading again is the
    /// settings page's part: it also forgets what the page still says.
    fn check_access(&self) {
        if self.fps.snapshot().access.is_some() {
            return;
        }
        let wanted = self
            .overlay
            .try_borrow()
            .is_ok_and(|overlay| overlay.on() && overlay.wants_fps());
        if wanted {
            self.fps.check();
        }
    }

    pub(super) fn toggle_overlay(&self) {
        let Some(make) = self.make_overlay.clone() else {
            tracing::warn!("no overlay window in this build");
            return;
        };
        if self.overlay.borrow().on() {
            self.overlay(|overlay| {
                overlay.turn_off();
                Ok(None)
            });
            return;
        }
        let run = self.run;
        let report: OverlayReport = Rc::new(move |event: OverlayEvent| {
            deliver(run, |running| {
                running.overlay(|overlay| overlay.event(event));
            });
        });
        self.overlay(|overlay| overlay.turn_on(make(report)?));
        self.check_access();
    }

    pub(super) fn overlay_settings_changed(&self, settings: &Stored) {
        self.overlay(|overlay| {
            overlay.set_firmware_zones(settings.firmware_thermal_zones)?;
            overlay.settings_changed(&settings.overlay).map(|()| None)
        });
        self.check_access();
    }

    /// Reads every part the overlay could show once, so that the settings page can say what
    /// this PC cannot give. A sleeping GPU is not woken and is not "unavailable".
    pub(super) fn check_availability(&self) {
        if self.checking.replace(true) {
            return;
        }
        if let Err(error) = self.hub.join(Consumer::Check, check_sink(self.run)) {
            tracing::warn!(%error, "overlay metrics not checked");
            self.stop_check();
            return;
        }
        let zones = self.stored.borrow().firmware_thermal_zones;
        let demand = demand_for(&Metric::ALL, zones);
        self.hub
            .send(Order::Watch(Consumer::Check, demand, CHECK_INTERVAL));
    }

    pub(super) fn availability_checked(&self, sample: &PerfSample) {
        if !self.checking.get() {
            return;
        }
        self.stop_check();
        let changed = match self.overlay.try_borrow_mut() {
            Ok(mut overlay) => overlay.checked(sample),
            Err(_) => false,
        };
        if changed {
            // a drawn overlay drops what turned out not to be there
            self.overlay(|overlay| overlay.apply().map(|()| None));
            self.context.refresh_status();
        }
    }

    pub(super) fn stop_check(&self) {
        self.checking.set(false);
        self.hub.leave(Consumer::Check);
    }

    pub(super) fn screens_changed(&self) {
        self.overlay(|overlay| overlay.screens_changed().map(|()| None));
    }
}

impl Shared {
    /// The settings page's **Show overlay** switch.
    pub fn toggle_overlay(&self) {
        self.act(Running::toggle_overlay);
    }

    /// The settings page was opened.
    pub fn check_overlay_metrics(&self) {
        self.act(Running::check_availability);
    }

    pub fn overlay_on(&self) -> bool {
        self.ask(|overlay| overlay.on()).unwrap_or(false)
    }

    /// The text the page keeps after an exclusive full screen app.
    pub fn overlay_message(&self) -> Option<&'static str> {
        self.ask(Controller::settings_text).flatten()
    }

    /// Why this PC cannot give a metric, once the overlay or the check has tried to read it.
    pub fn overlay_unavailable(&self, metric: Metric) -> Option<&'static str> {
        self.ask(|overlay| overlay.unavailable(metric)).flatten()
    }

    fn ask<T>(&self, question: impl FnOnce(&Controller) -> T) -> Option<T> {
        let running = self.running.borrow().clone()?;
        let overlay = running.overlay.try_borrow().ok()?;
        Some(question(&overlay))
    }
}
