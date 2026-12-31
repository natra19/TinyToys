//! The [`Module`] the app drives, and the handle the settings page uses.

mod live;
#[cfg(test)]
pub(crate) mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use tt_core::settings::Converter as Stored;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use crate::window::{Converter, Desktop, Remembered, Services};

/// The hotkey's action: opens, brings forward, or closes the focused window.
pub(crate) const OPEN: &str = "open-converter";
/// The tray entry and the page's button: opens or brings forward, never closes.
pub(crate) const SHOW: &str = "show-converter";
const STATUS: &str = "Units, time and time zones";
const OPEN_FAILED: &str = "Converter could not be opened.";

thread_local! {
    /// Where the answers of the clipboard thread and deferred closes end up.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

/// Told by the clipboard thread: the text and whether it is on the clipboard.
type Report = Box<dyn Fn(String, bool) + Send>;
type MakeDesktop = Box<dyn Fn(Report) -> std::io::Result<Rc<dyn Desktop>>>;

struct Running {
    context: ModuleContext,
    run: u64,
    desktop: Rc<dyn Desktop>,
    stored: RefCell<Stored>,
    window: RefCell<Option<Converter>>,
}

impl Running {
    fn show(&self) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.bring_forward();
            return;
        }
        self.desktop.remember_focus();
        let run = self.run;
        let services = Services {
            desktop: self.desktop.clone(),
            context: self.context.clone(),
            close: Rc::new(move || deliver(run, Running::close)),
        };
        let appearance = self.context.appearance();
        match Converter::open(services, &self.stored.borrow(), &appearance) {
            Ok(window) => *self.window.borrow_mut() = Some(window),
            Err(error) => {
                tracing::error!(%error, "Converter window not made");
                self.context.show_notice(OPEN_FAILED);
            }
        }
    }

    fn toggle(&self) {
        let focused = self
            .window
            .borrow()
            .as_ref()
            .is_some_and(Converter::has_keyboard);
        if focused {
            self.close();
        } else {
            self.show();
        }
    }

    /// Saves what is remembered and destroys the window.
    fn close(&self) {
        let Some(window) = self.window.borrow_mut().take() else {
            return;
        };
        let Remembered {
            tab,
            time_mode,
            category,
            units,
        } = window.remembered();
        {
            // the next opening may come before the settings are told
            let mut stored = self.stored.borrow_mut();
            stored.last_tab = tab;
            stored.time_mode = time_mode;
            stored.category = category;
            stored.units.clone_from(&units);
        }
        self.context.edit_settings(move |settings| {
            let converter = &mut settings.converter;
            converter.last_tab = tab;
            converter.time_mode = time_mode;
            converter.category = category;
            converter.units = units;
        });
    }

    fn with_window(&self, work: impl FnOnce(&Converter)) {
        if let Some(window) = self.window.borrow().as_ref() {
            work(window);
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

    /// The page's **Open Converter** button.
    pub fn open(&self) {
        self.act(Running::show);
    }
}

/// The Converter tool.
pub struct ConverterModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    shared: Rc<Shared>,
    make_desktop: MakeDesktop,
}

impl ConverterModule {
    pub fn new(shared: Rc<Shared>, bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        Self {
            bindings,
            shared,
            make_desktop: Box::new(|report| Ok(Rc::new(live::Live::start(report)?))),
        }
    }
}

#[cfg(test)]
impl ConverterModule {
    /// With a desktop that records instead of acting.
    fn with_desktop(shared: Rc<Shared>, desktop: Rc<crate::window::fake::Fake>) -> Self {
        Self {
            bindings: |_| Vec::new(),
            shared,
            make_desktop: Box::new(move |_| Ok(desktop.clone())),
        }
    }
}

impl Module for ConverterModule {
    fn id(&self) -> ModuleId {
        ModuleId::Converter
    }

    fn hotkeys(&self, settings: &Settings) -> Vec<HotkeyBinding> {
        (self.bindings)(settings)
    }

    fn start(&mut self, context: ModuleContext, settings: &Settings) -> Result<(), ModuleError> {
        self.stop();
        let run = RUNS.get() + 1;
        RUNS.set(run);
        let report: Report = Box::new(move |text, written| {
            // fails only once the event loop is gone, when nothing is left to show
            drop(slint::invoke_from_event_loop(move || {
                deliver(run, |running| {
                    running.with_window(|window| window.copied(&text, written));
                });
            }));
        });
        let desktop = (self.make_desktop)(report).map_err(ModuleError::new)?;
        let running = Rc::new(Running {
            context,
            run,
            desktop,
            stored: RefCell::new(settings.converter.clone()),
            window: RefCell::new(None),
        });
        ACTIVE.set(Rc::downgrade(&running));
        *self.shared.running.borrow_mut() = Some(running);
        Ok(())
    }

    fn stop(&mut self) {
        let Some(running) = self.shared.running.borrow_mut().take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.close();
    }

    fn on_action(&mut self, action: &str) {
        match action {
            OPEN => self.shared.act(Running::toggle),
            SHOW => self.shared.open(),
            _ => tracing::warn!("unknown action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.shared.act(|running| {
            *running.stored.borrow_mut() = settings.converter.clone();
            let appearance = running.context.appearance();
            running.with_window(|window| {
                window.set_appearance(&appearance);
                window.settings_changed(&settings.converter);
            });
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        self.shared.act(|running| {
            let appearance = running.context.appearance();
            running.with_window(|window| match event {
                SystemEvent::SettingsChanged => window.set_appearance(&appearance),
                SystemEvent::TimeChanged | SystemEvent::Resumed => window.clock_changed(),
                SystemEvent::DisplayChanged => {}
            });
        });
    }

    fn status(&self) -> String {
        STATUS.to_owned()
    }
}
