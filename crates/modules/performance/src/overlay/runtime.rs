//! The running overlay: joins the sampler while it is drawn and hands the window only what
//! changed.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::Instant;

use tt_core::perf::{Demand, PerfSample};
use tt_core::settings::Overlay;
use tt_win::window_style::Point;

use super::content::{Content, compose_with};
use super::demand::{INTERVAL, demand_for};
use super::fps::Runtime;
use super::history::History;
use super::metrics::{Access, Metric, State, chosen, fps_unavailable, read, read_fps};
use super::place::{MARGIN, Screen, choose, position};
use super::visibility::{Event, Visibility};
use super::window::{OverlayError, OverlayEvent, OverlayWindow};
use crate::sampler::{Consumer, Hub, Order, Sink};

/// Shown when the window or the sampler cannot be made.
pub(crate) const SHOW_FAILED: &str = "Couldn't show the overlay.";

/// What the window shows now.
struct Drawn {
    content: Content,
    size: (i32, i32),
    at: Option<Point>,
    opacity: Option<u8>,
}

pub(crate) struct Controller {
    hub: Rc<Hub>,
    settings: Overlay,
    visibility: Visibility,
    /// Shared by the runs of the module.
    noticed: Rc<Cell<bool>>,
    make_sink: Box<dyn Fn() -> Sink>,
    /// Some while switched on.
    window: Option<Box<dyn OverlayWindow>>,
    screens: Vec<Screen>,
    active: Option<String>,
    drawn: Option<Drawn>,
    sampling: bool,
    /// The last demand and when it was first sent: older samples were asked for otherwise.
    asked: Option<(Demand, Instant)>,
    last: Option<PerfSample>,
    /// 1 Hz ring buffer retained only while shown; dropped on hide.
    history: History,
    /// When the history last got a second.
    ticked: Option<Instant>,
    /// Latched once FPS or 1% low reaches 4 digits; reset on hide.
    four_digit_fps: bool,
    /// Foreground PID last seen by FPS capture, to reset FPS traces on game switch.
    last_pid: Option<u32>,
    /// What this PC was found not to give. Kept while the overlay is hidden.
    unavailable: BTreeMap<Metric, &'static str>,
    /// The frame capture; `None` where there is none.
    fps: Option<Runtime>,
    access: Access,
    /// The setting `firmware_thermal_zones`.
    firmware_zones: bool,
}

impl Controller {
    pub(crate) fn new(
        hub: Rc<Hub>,
        settings: Overlay,
        noticed: Rc<Cell<bool>>,
        make_sink: Box<dyn Fn() -> Sink>,
    ) -> Self {
        Self {
            hub,
            visibility: Visibility::new(settings.show, noticed.get()),
            settings,
            noticed,
            make_sink,
            window: None,
            screens: Vec::new(),
            active: None,
            drawn: None,
            sampling: false,
            asked: None,
            last: None,
            history: History::default(),
            ticked: None,
            four_digit_fps: false,
            last_pid: None,
            unavailable: BTreeMap::new(),
            fps: None,
            access: Access::default(),
            firmware_zones: false,
        }
    }

    pub(crate) fn on(&self) -> bool {
        self.visibility.on()
    }

    pub(crate) fn settings_text(&self) -> Option<&'static str> {
        self.visibility.settings_text()
    }

    pub(crate) fn unavailable(&self, metric: Metric) -> Option<&'static str> {
        if metric.is_fps() {
            return fps_unavailable(self.access);
        }
        self.unavailable.get(&metric).copied()
    }

    pub(crate) fn set_fps(&mut self, fps: Runtime) {
        self.fps = Some(fps);
    }

    /// One of the FPS metrics is chosen.
    pub(crate) fn wants_fps(&self) -> bool {
        chosen(&self.settings).into_iter().any(Metric::is_fps)
    }

    /// True if it changed.
    pub(crate) fn set_fps_access(&mut self, access: Access) -> Result<bool, OverlayError> {
        if self.access == access {
            return Ok(false);
        }
        self.access = access;
        self.apply()?;
        Ok(true)
    }

    /// The capture's timer fired or its thread has news.
    pub(crate) fn fps_wake(&mut self) -> Result<(), OverlayError> {
        if let Some(fps) = self.fps.as_mut() {
            fps.update();
        }
        // the sampler sets the rhythm of the history; the capture's timer only without it
        let due = self
            .ticked
            .is_none_or(|at| at.elapsed() >= INTERVAL * 9 / 10);
        if self.visibility.shown() && !self.sampling && due {
            let states = self.states();
            self.record_tick(&states);
        }
        self.apply()
    }

    /// Ends the capture and waits for it.
    pub(crate) fn shutdown_fps(&mut self) {
        if let Some(fps) = self.fps.as_mut() {
            fps.shutdown();
        }
    }

    /// Returns a notice to show. On an error the overlay is off again.
    pub(crate) fn turn_on(
        &mut self,
        mut window: Box<dyn OverlayWindow>,
    ) -> Result<Option<&'static str>, OverlayError> {
        let front = window.foreground();
        self.screens = window.screens();
        self.window = Some(window);
        self.visibility.handle(Event::Toggled(true));
        self.event(OverlayEvent::Foreground(front))
    }

    /// Removes the window and the demand.
    pub(crate) fn turn_off(&mut self) {
        self.visibility.handle(Event::Toggled(false));
        self.hide();
        self.window = None;
    }

    pub(crate) fn event(
        &mut self,
        event: OverlayEvent,
    ) -> Result<Option<&'static str>, OverlayError> {
        if self.window.is_none() {
            return Ok(None);
        }
        let event = match event {
            OverlayEvent::Foreground(front) => {
                // without a window in front the last monitor stays
                if front.monitor.is_some() {
                    self.active.clone_from(&front.monitor);
                }
                if front.pid != 0 && self.last_pid.is_some_and(|prev| prev != front.pid) {
                    self.history.clear_fps();
                }
                if front.pid != 0 {
                    self.last_pid = Some(front.pid);
                }
                if let Some(fps) = self.fps.as_mut() {
                    fps.foreground(front.pid);
                }
                Event::Foreground(front)
            }
            OverlayEvent::Locked(locked) => Event::Locked(locked),
            OverlayEvent::Sized(size) => {
                if let Some(drawn) = self.drawn.as_mut() {
                    drawn.size = size;
                    // Windows may have moved it too, so it is placed again
                    drawn.at = None;
                    self.apply()?;
                }
                return Ok(None);
            }
            OverlayEvent::Failed => {
                return Err(OverlayError("the window could not be set up".to_owned()));
            }
        };
        let notice = self.visibility.handle(event);
        self.noticed.set(self.visibility.noticed());
        self.apply()?;
        Ok(notice)
    }

    pub(crate) fn screens_changed(&mut self) -> Result<(), OverlayError> {
        let Some(window) = self.window.as_mut() else {
            return Ok(());
        };
        self.screens = window.screens();
        // the change may have moved the window
        if let Some(drawn) = self.drawn.as_mut() {
            drawn.at = None;
        }
        self.apply()
    }

    pub(crate) fn settings_changed(&mut self, settings: &Overlay) -> Result<(), OverlayError> {
        if *settings == self.settings {
            return Ok(());
        }
        self.settings = settings.clone();
        self.visibility.handle(Event::Rule(settings.show));
        self.apply()
    }

    /// Takes the setting; what was found about the temperature under the old one is dropped.
    pub(crate) fn set_firmware_zones(&mut self, on: bool) -> Result<(), OverlayError> {
        if self.firmware_zones == on {
            return Ok(());
        }
        self.firmware_zones = on;
        self.unavailable.remove(&Metric::CpuTemp);
        self.apply()
    }

    /// One that arrives after the overlay was hidden is dropped.
    pub(crate) fn sample(&mut self, sample: PerfSample) -> Result<(), OverlayError> {
        if !self.sampling || self.asked.is_none_or(|(_, since)| sample.at < since) {
            return Ok(());
        }
        self.note(&chosen(&self.settings), &sample);
        self.last = Some(sample);
        let states = self.states();
        self.record_tick(&states);
        self.apply()
    }

    /// Takes what a sample of every part says this PC cannot give. True if that changed.
    pub(crate) fn checked(&mut self, sample: &PerfSample) -> bool {
        let before = self.unavailable.clone();
        self.note(&Metric::ALL, sample);
        before != self.unavailable
    }

    fn note(&mut self, metrics: &[Metric], sample: &PerfSample) {
        for &metric in metrics {
            match read(metric, sample) {
                State::Unavailable(reason) => self.unavailable.insert(metric, reason),
                State::Value(_) | State::Missing(_) => self.unavailable.remove(&metric),
            };
        }
    }

    fn record_tick(&mut self, states: &[(Metric, State)]) {
        self.ticked = Some(Instant::now());
        self.history.push(states);
    }

    fn latch(&mut self, states: &[(Metric, State)]) {
        for (_, state) in states {
            if let State::Value(value) = state
                && value.four_digit
            {
                self.four_digit_fps = true;
            }
        }
    }

    fn states(&self) -> Vec<(Metric, State)> {
        chosen(&self.settings)
            .into_iter()
            .map(|metric| {
                let state = match (self.unavailable(metric), &self.last) {
                    (Some(reason), _) => State::Unavailable(reason),
                    _ if metric.is_fps() => {
                        let reading = self.fps.as_ref().map(Runtime::reading);
                        read_fps(metric, reading.unwrap_or_default())
                    }
                    (None, Some(sample)) => read(metric, sample),
                    (None, None) => State::Missing(metric.label()),
                };
                (metric, state)
            })
            .collect()
    }

    /// Brings the window and the demand up to date.
    pub(crate) fn apply(&mut self) -> Result<(), OverlayError> {
        if !self.visibility.shown() {
            self.hide();
            return Ok(());
        }
        self.demand()?;
        let wanted = self.wants_fps() && self.access.usable;
        if let Some(fps) = self.fps.as_mut() {
            fps.set_active(wanted);
        }
        let target_screen = choose(
            &self.screens,
            &self.settings.monitor,
            self.active.as_deref(),
        )
        .cloned();
        let states = self.states();
        // before the drawing, so that a fourth digit never lands in a slot of three
        self.latch(&states);
        let mut content = compose_with(
            &self.settings,
            &states,
            Some(&self.history),
            self.four_digit_fps,
        );
        if let Some(screen) = &target_screen {
            let scale = (screen.dpi.max(48) as f32) / 96.0;
            let usable_w = ((screen.bounds.width - 2 * MARGIN).max(120) as f32) / scale;
            let usable_h = ((screen.bounds.height - 2 * MARGIN).max(80) as f32) / scale;
            content.max_logical = Some((usable_w, usable_h));
        }
        let Some(window) = self.window.as_mut() else {
            return Ok(());
        };
        if self.drawn.as_ref().is_none_or(|d| d.content != content) {
            let size = window.show(&content)?;
            let (at, opacity) = self
                .drawn
                .take()
                .map_or((None, None), |d| (d.at, d.opacity));
            self.drawn = Some(Drawn {
                content,
                size,
                at,
                opacity,
            });
        }
        let Some(drawn) = self.drawn.as_mut() else {
            return Ok(());
        };
        if drawn.opacity != Some(self.settings.opacity) {
            window.set_opacity(self.settings.opacity)?;
            drawn.opacity = Some(self.settings.opacity);
        }
        if let Some(screen) = target_screen {
            let at = position(
                screen.bounds,
                drawn.size,
                self.settings.corner,
                self.settings.offset_x,
                self.settings.offset_y,
                screen.dpi,
            );
            if drawn.at != Some(at) {
                window.place(at)?;
                drawn.at = Some(at);
            }
        }
        Ok(())
    }

    /// Asks the sampler for what the chosen metrics need.
    fn demand(&mut self) -> Result<(), OverlayError> {
        let demand = demand_for(&chosen(&self.settings), self.firmware_zones);
        if demand.is_nothing() {
            self.leave();
            return Ok(());
        }
        if !self.sampling {
            self.hub
                .join(Consumer::Overlay, (self.make_sink)())
                .map_err(|error| OverlayError(error.to_string()))?;
            self.sampling = true;
        }
        if self.asked.is_none_or(|(asked, _)| asked != demand) {
            self.asked = Some((demand, Instant::now()));
        }
        self.hub
            .send(Order::Watch(Consumer::Overlay, demand, INTERVAL));
        Ok(())
    }

    fn hide(&mut self) {
        if let Some(fps) = self.fps.as_mut() {
            fps.set_active(false);
        }
        self.history.clear();
        self.ticked = None;
        self.four_digit_fps = false;
        if self.drawn.take().is_some()
            && let Some(window) = self.window.as_mut()
        {
            window.hide();
        }
        self.leave();
    }

    fn leave(&mut self) {
        if std::mem::take(&mut self.sampling) {
            self.hub.leave(Consumer::Overlay);
        }
        self.last = None;
        self.asked = None;
    }
}

#[cfg(test)]
mod tests;
