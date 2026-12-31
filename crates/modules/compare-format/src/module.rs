//! The [`Module`] the app drives, and the handle the settings page uses.

mod live;
#[cfg(test)]
pub(crate) mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use tt_core::settings::CompareFormat as Stored;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use crate::window::{Desktop, OpenWindow, Reply, Reporter, Services};

/// The action of the hotkey, the tray entry and the page's button: opens the window or brings
/// it forward. It never closes it: closing drops the content.
pub const OPEN: &str = "open-compare-format";
const STATUS: &str = "Ready";
const OPEN_FAILED: &str = "Compare & Format could not be opened.";

thread_local! {
    /// Where the answers of other threads and deferred closes end up.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

type MakeDesktop = Box<dyn Fn(Reporter) -> std::io::Result<Rc<dyn Desktop>>>;

struct Running {
    context: ModuleContext,
    run: u64,
    desktop: Rc<dyn Desktop>,
    stored: RefCell<Stored>,
    window: RefCell<Option<OpenWindow>>,
    /// Counts the windows of this run.
    opened: Cell<u64>,
}

impl Running {
    fn show(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.bring_forward();
            return;
        }
        self.desktop.remember_focus();
        self.opened.set(self.opened.get() + 1);
        let run = self.run;
        let services = Services {
            desktop: self.desktop.clone(),
            context: self.context.clone(),
            close: Rc::new(move || deliver(run, Running::close)),
        };
        let appearance = self.context.appearance();
        let stored = self.stored.borrow().clone();
        match OpenWindow::open(services, &stored, &appearance, self.opened.get()) {
            Ok(window) => *self.window.borrow_mut() = Some(window),
            Err(error) => {
                tracing::error!(%error, "Compare & Format window not made");
                self.context.show_notice(OPEN_FAILED);
            }
        }
    }

    /// Saves the size and destroys the window with everything in it.
    fn close(&self) {
        let Some(window) = self.window.borrow_mut().take() else {
            return;
        };
        if let Some((width, height)) = window.size() {
            let changed = {
                // the next opening may come before the settings are told
                let mut stored = self.stored.borrow_mut();
                let before = (stored.window_width, stored.window_height);
                (stored.window_width, stored.window_height) = (width, height);
                before != (width, height)
            };
            if changed {
                self.context.edit_settings(move |settings| {
                    settings.compare_format.window_width = width;
                    settings.compare_format.window_height = height;
                });
            }
        }
    }

    fn reply(&self, reply: Reply) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.reply(reply);
        } else if let Reply::Saved(false) = reply {
            self.context.show_notice(crate::window::SAVE_FAILED);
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

    /// The page's **Open Compare & Format** button.
    pub fn open(&self) {
        self.act(Running::show);
    }
}

/// The Compare & Format tool.
pub struct CompareModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
    make_desktop: MakeDesktop,
    saves: live::Saves,
}

impl CompareModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        let saves = live::Saves::default();
        let of_runs = saves.clone();
        Self {
            bindings,
            shared,
            make_desktop: Box::new(move |report| {
                Ok(Rc::new(live::Live::start(report, of_runs.clone())?))
            }),
            saves,
        }
    }
}

/// The module lives as long as the app, so this is where a save asked for is waited for
/// before the process ends.
impl Drop for CompareModule {
    fn drop(&mut self) {
        self.saves.wait();
    }
}

impl Module for CompareModule {
    fn id(&self) -> ModuleId {
        ModuleId::CompareFormat
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        self.stop();
        let run = RUNS.get() + 1;
        RUNS.set(run);
        let report: Reporter = std::sync::Arc::new(move |reply| {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| running.reply(reply));
            }));
        });
        let desktop = (self.make_desktop)(report).map_err(ModuleError::new)?;
        let running = Rc::new(Running {
            context,
            run,
            desktop,
            stored: RefCell::new(settings.compare_format.clone()),
            window: RefCell::new(None),
            opened: Cell::new(0),
        });
        ACTIVE.set(Rc::downgrade(&running));
        *self.shared.running.borrow_mut() = Some(running);
        Ok(())
    }

    /// Closes the window and ends the worker.
    fn stop(&mut self) {
        let Some(running) = self.shared.running.borrow_mut().take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.close();
    }

    fn on_action(&mut self, action: &str) {
        match action {
            OPEN => self.shared.open(),
            _ => tracing::warn!("unknown action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.shared.act(|running| {
            *running.stored.borrow_mut() = settings.compare_format.clone();
            let appearance = running.context.appearance();
            if let Some(window) = running.window.borrow().as_ref() {
                window.set_appearance(&appearance);
                window.settings_changed(&settings.compare_format);
            }
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        if event != SystemEvent::SettingsChanged {
            return;
        }
        self.shared.act(|running| {
            let appearance = running.context.appearance();
            if let Some(window) = running.window.borrow().as_ref() {
                window.set_appearance(&appearance);
            }
        });
    }

    fn status(&self) -> String {
        STATUS.to_owned()
    }
}

#[cfg(test)]
impl CompareModule {
    /// With a desktop that records instead of acting.
    fn with_desktop(shared: Rc<Shared>, desktop: Rc<crate::window::fake::Fake>) -> Self {
        Self {
            bindings: |_| Vec::new(),
            shared,
            make_desktop: Box::new(move |_| Ok(desktop.clone())),
            saves: live::Saves::default(),
        }
    }
}
