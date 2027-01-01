//! The [`Module`] the app drives, and the handle the settings page uses. A window has its own
//! engine threads: closing it ends them, with all history and process data.

mod overlay;
mod record;

use self::overlay::{Reports, capture_runtime, overlay_sink, watch_access};
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use tt_core::settings::Performance as Stored;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use crate::engine::{Engine, Event, Live, Reply, Report, Restores, Services};
use crate::fps::Fps;
use crate::overlay::runtime::Controller;
use crate::overlay::{OverlayError, OverlayReport, OverlayWindow};
use crate::record::service::History;
use crate::sampler::{Hub, MakeSource};
use crate::window::OpenWindow;

/// The action of the hotkey and the tray entry: opens a closed window, brings a background one
/// forward and closes the focused one.
pub const OPEN: &str = "open-performance";
/// Quick Access: opens the window or brings it forward, and never closes it.
pub const SHOW: &str = "show-performance";
/// Shows or hides the overlay: hotkey, tray check item and the settings page's switch.
pub const TOGGLE_OVERLAY: &str = "toggle-overlay";
const STATUS: &str = "Ready";
const OPEN_FAILED: &str = "Performance could not be opened.";

thread_local! {
    /// Where the answers of other threads and deferred closes end up.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

/// The threads of one window.
pub(crate) trait Threads: Engine {
    fn shutdown(&self);
    /// On the UI thread: the event for the window.
    fn event(&self, reply: Reply) -> Option<Event>;
}

impl Threads for Live {
    fn shutdown(&self) {
        Live::shutdown(self);
    }

    fn event(&self, reply: Reply) -> Option<Event> {
        Live::event(self, reply)
    }
}

type MakeThreads = Box<dyn Fn(Report, Restores, Rc<Hub>) -> std::io::Result<Rc<dyn Threads>>>;
/// Makes the overlay window; `report` carries what it then sees.
pub type MakeOverlay = Box<dyn Fn(OverlayReport) -> Result<Box<dyn OverlayWindow>, OverlayError>>;

struct Open {
    window: OpenWindow,
    threads: Rc<dyn Threads>,
}

struct Running {
    context: ModuleContext,
    run: u64,
    make_threads: Rc<MakeThreads>,
    restores: Restores,
    stored: RefCell<Stored>,
    /// The one sampler thread of the window and the overlay.
    hub: Rc<Hub>,
    make_overlay: Option<Rc<MakeOverlay>>,
    overlay: RefCell<Controller>,
    fps: Fps,
    /// From the overlay's frame capture, passed on after each call into the overlay.
    reports: Reports,
    /// The page's one read of the overlay's parts is under way.
    checking: Cell<bool>,
    open: RefCell<Option<Open>>,
    /// Counts the windows of this run.
    opened: Cell<u64>,
    /// Shared with all runs.
    history: Rc<History>,
}

impl Running {
    fn show(&self) {
        if let Some(open) = self.open.borrow().as_ref() {
            open.window.bring_forward();
            return;
        }
        match self.make_window() {
            Ok(open) => *self.open.borrow_mut() = Some(open),
            Err(error) => {
                tracing::error!(%error, "Performance window not made");
                self.context.show_notice(OPEN_FAILED);
            }
        }
    }

    fn make_window(&self) -> Result<Open, Box<dyn std::error::Error>> {
        self.opened.set(self.opened.get() + 1);
        let (run, serial) = (self.run, self.opened.get());
        let report: Report = Arc::new(move |reply| {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| running.reply(serial, reply));
            }));
        });
        let threads = (self.make_threads)(report, self.restores.clone(), self.hub.clone())?;
        let services = Services {
            engine: threads.clone(),
            context: self.context.clone(),
            close: Rc::new(move || deliver(run, Running::close)),
            toggle_overlay: Rc::new(move || deliver(run, Running::toggle_overlay)),
        };
        let appearance = self.context.appearance();
        let stored = self.stored.borrow().clone();
        let window = OpenWindow::open(services, &stored, &appearance)?;
        // the present state, and whether this build has an overlay at all
        window.overlay_started(
            self.make_overlay.is_some(),
            self.overlay.borrow().on(),
            stored.overlay.toggle_hotkey,
        );
        window.attach_history(self.history_archive(run, serial));
        Ok(Open { window, threads })
    }

    fn toggle(&self) {
        let focused = self
            .open
            .borrow()
            .as_ref()
            .is_some_and(|open| open.window.is_focused());
        if focused {
            self.close();
        } else {
            self.show();
        }
    }

    /// Saves the size, destroys the window with everything in it and ends its threads.
    fn close(&self) {
        let Some(open) = self.open.borrow_mut().take() else {
            return;
        };
        let size = open.window.size();
        let Open { window, threads } = open;
        drop(window);
        threads.shutdown();
        let Some((width, height)) = size else {
            return;
        };
        let changed = {
            // the next opening may come before the settings are told
            let mut stored = self.stored.borrow_mut();
            let before = (stored.window_width, stored.window_height);
            (stored.window_width, stored.window_height) = (width, height);
            before != (width, height)
        };
        if changed {
            self.context.edit_settings(move |settings| {
                settings.performance.window_width = width;
                settings.performance.window_height = height;
            });
        }
    }

    /// What comes for a window that was closed is dropped.
    fn reply(&self, serial: u64, reply: Reply) {
        if serial != self.opened.get() {
            return;
        }
        if let Some(open) = self.open.borrow().as_ref()
            && let Some(event) = open.threads.event(reply)
        {
            open.window.event(event);
        }
    }

    fn with_window(&self, work: impl FnOnce(&OpenWindow)) {
        if let Some(open) = self.open.borrow().as_ref() {
            work(&open.window);
        }
    }
}

/// Runs on the UI thread; what comes for a run that ended is dropped.
fn deliver(run: u64, work: impl FnOnce(&Running)) {
    if let Some(running) = ACTIVE.with_borrow(Weak::upgrade)
        && running.run == run
    {
        let mut work = Some(work);
        running.context.guard(|| {
            if let Some(work) = work.take() {
                work(&running);
            }
        });
    }
}

/// What the settings page and the module share.
#[derive(Default)]
pub struct Shared {
    running: RefCell<Option<Rc<Running>>>,
    /// Outlives the module's runs: a switched off tool keeps the access and shows it.
    fps: Fps,
    /// The overlay listens to `fps`: once, for all runs.
    watching: Cell<bool>,
    /// Outlives the module's runs: the history can be cleared while the tool is off, and a
    /// jumped clock is remembered until the app restarts.
    history: Rc<History>,
}

impl Shared {
    fn act(&self, work: impl FnOnce(&Running)) {
        let running = self.running.borrow().clone();
        if let Some(running) = running {
            let mut work = Some(work);
            running.context.guard(|| {
                if let Some(work) = work.take() {
                    work(&running);
                }
            });
        }
    }

    /// FPS access, for the settings page and the capture.
    pub fn fps(&self) -> &Fps {
        &self.fps
    }

    /// The page's **Open Performance** button.
    pub fn open(&self) {
        self.act(Running::show);
    }
}

/// The Performance tool.
pub struct PerformanceModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
    make_threads: Rc<MakeThreads>,
    make_source: MakeSource,
    make_overlay: Option<Rc<MakeOverlay>>,
    /// The exclusive full screen notice was shown: once per app run.
    noticed: Rc<Cell<bool>>,
}

impl PerformanceModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self {
            bindings,
            shared,
            make_threads: Rc::new(Box::new(|report, restores, hub| {
                Ok(Rc::new(Live::start(report, restores, hub)?))
            })),
            make_source: crate::sampler::Windows::make(),
            make_overlay: None,
            noticed: Rc::default(),
        }
    }

    /// Without this there is no overlay: no tray entry, and the action does nothing.
    pub fn with_overlay(mut self, make: MakeOverlay) -> Self {
        self.make_overlay = Some(Rc::new(make));
        self
    }
}

impl Module for PerformanceModule {
    fn id(&self) -> ModuleId {
        ModuleId::Performance
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    /// The window's threads come with the window. One thread for the FPS capture starts here,
    /// cleans up after a killed run and waits.
    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        self.stop();
        let run = RUNS.get() + 1;
        RUNS.set(run);
        let hub = Rc::new(Hub::new(self.make_source.clone()));
        let fps = self.shared.fps.clone();
        if !self.shared.watching.replace(true) {
            watch_access(&fps);
        }
        fps.stored(settings.performance.fps_added_by_app);
        let reports = Reports::default();
        let mut overlay = Controller::new(
            hub.clone(),
            settings.performance.overlay.clone(),
            self.noticed.clone(),
            Box::new(move || overlay_sink(run)),
        );
        let mut capture = capture_runtime(run, &reports);
        capture.clean_up();
        overlay.set_fps(capture);
        if let Err(error) = overlay.set_firmware_zones(settings.performance.firmware_thermal_zones)
        {
            tracing::warn!(%error, "thermal zone setting not taken");
        }
        if let Err(error) = overlay.set_fps_access(fps.snapshot().into()) {
            tracing::warn!(%error, "FPS access not taken");
        }
        let running = Rc::new(Running {
            context,
            run,
            hub,
            make_overlay: self.make_overlay.clone(),
            overlay: RefCell::new(overlay),
            fps,
            reports,
            checking: Cell::new(false),
            make_threads: self.make_threads.clone(),
            restores: Restores::default(),
            stored: RefCell::new(settings.performance.clone()),
            open: RefCell::new(None),
            opened: Cell::new(0),
            history: self.shared.history.clone(),
        });
        ACTIVE.set(Rc::downgrade(&running));
        running.start_history();
        *self.shared.running.borrow_mut() = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(running) = self.shared.running.borrow_mut().take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.stop_history();
        running.stop_check();
        running.overlay.borrow_mut().turn_off();
        running.overlay.borrow_mut().shutdown_fps();
        running.report_capture();
        running.close();
    }

    fn on_action(&mut self, action: &str) {
        match action {
            OPEN => self.shared.act(Running::toggle),
            SHOW => self.shared.act(Running::show),
            TOGGLE_OVERLAY => self.shared.act(Running::toggle_overlay),
            _ => tracing::warn!("unknown action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.shared.act(|running| {
            *running.stored.borrow_mut() = settings.performance.clone();
            running.overlay_settings_changed(&settings.performance);
            running.history_settings_changed(&settings.performance);
            let appearance = running.context.appearance();
            running.with_window(|window| {
                window.appearance_changed(&appearance);
                window.settings_changed(&settings.performance);
            });
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        if event == SystemEvent::DisplayChanged {
            self.shared.act(Running::screens_changed);
        }
        if event != SystemEvent::SettingsChanged {
            return;
        }
        self.shared.act(|running| {
            let appearance = running.context.appearance();
            running.with_window(|window| window.appearance_changed(&appearance));
        });
    }

    fn status(&self) -> String {
        STATUS.to_owned()
    }
}

#[cfg(test)]
impl PerformanceModule {
    /// With threads that record instead of acting.
    fn with_threads(shared: Rc<Shared>, make_threads: MakeThreads) -> Self {
        let mut module = Self::new(shared, |_| Vec::new());
        module.make_threads = Rc::new(make_threads);
        module
    }

    /// With a sampler that reads nothing from this PC.
    fn with_source(mut self, make: MakeSource) -> Self {
        self.make_source = make;
        self
    }
}
