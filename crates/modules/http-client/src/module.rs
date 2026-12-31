//! The [`Module`] the app drives.

mod live;
#[cfg(test)]
pub(crate) mod tests;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use tt_core::settings::HttpClient as Stored;
use tt_core::{HotkeyBinding, Module, ModuleContext, ModuleError, ModuleId, Settings, SystemEvent};

use tt_http::store::local::LocalStore;

use crate::adapters::Dpapi;
use crate::window::desktop::{Desktop, Reply, Reporter};
use crate::window::forget::{Forget, forget_stored};
use crate::window::{OpenWindow, Services};

/// Opens the window or brings it forward: hotkey, tray entry and the page's button.
pub const OPEN: &str = "open-http-client";
/// Settings, `Secrets`, `Forget all`: stored values and tokens go; plain `Globals` stay.
pub const FORGET_SECRETS: &str = "forget-http-secrets";
/// Settings, `Allowed hosts and files`, `Forget all`: the next send asks again.
pub const FORGET_ALLOWED: &str = "forget-http-allowed";
/// Settings, `Certificate exceptions`, `Forget`: every request is checked again.
pub const FORGET_CERTIFICATE_EXCEPTIONS: &str = "forget-http-certificate-exceptions";
const STATUS: &str = "Ready";
const OPEN_FAILED: &str = "HTTP Client could not be opened.";

thread_local! {
    /// Where the answers of other threads and deferred closes end up.
    static ACTIVE: RefCell<Weak<Running>> = const { RefCell::new(Weak::new()) };
    /// Tells the events of one run from those of the run before it.
    static RUNS: Cell<u64> = const { Cell::new(0) };
}

type MakeDesktop = Box<dyn Fn(Reporter) -> std::io::Result<Rc<dyn Desktop>>>;

/// What a running tool holds. The window, with its requests, exists only while it is open.
struct Running {
    context: ModuleContext,
    run: u64,
    desktop: Rc<dyn Desktop>,
    stored: RefCell<Stored>,
    window: RefCell<Option<OpenWindow>>,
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
        let stored = self.stored.borrow().clone();
        match OpenWindow::open(services, &stored, &appearance) {
            Ok(window) => *self.window.borrow_mut() = Some(window),
            Err(error) => {
                tracing::error!(%error, "HTTP Client window not made");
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
                    settings.http_client.window_width = width;
                    settings.http_client.window_height = height;
                });
            }
        }
    }

    /// On the open window's copy when there is one, so that it does not write the old one back.
    fn forget(&self, what: Forget) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.forget(what);
            return;
        }
        let folder = self.context.paths().http_dir();
        let store = std::sync::Arc::new(LocalStore::new(folder, Dpapi));
        let done = self.desktop.reporter();
        self.desktop.disk(Box::new(move || {
            if !forget_stored(&store, what) {
                done(Reply::ForgetFailed);
            }
        }));
    }

    fn reply(&self, reply: Reply) {
        if let Some(window) = self.window.borrow().as_ref() {
            window.reply(reply);
        } else if matches!(reply, Reply::ForgetFailed) {
            self.context.show_notice(crate::window::forget::FAILED);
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

/// The HTTP Client tool.
pub struct HttpClientModule {
    /// The app's catalog owns the shortcuts and their labels.
    bindings: fn(&Settings) -> Vec<HotkeyBinding>,
    running: Option<Rc<Running>>,
    make_desktop: MakeDesktop,
    saves: live::Saves,
}

impl HttpClientModule {
    pub fn new(bindings: fn(&Settings) -> Vec<HotkeyBinding>) -> Self {
        let saves = live::Saves::default();
        let of_runs = saves.clone();
        Self {
            bindings,
            running: None,
            make_desktop: Box::new(move |report| {
                Ok(Rc::new(live::Live::start(report, of_runs.clone())?))
            }),
            saves,
        }
    }

    fn act(&self, work: impl FnOnce(&Running)) {
        if let Some(running) = &self.running {
            let mut work = Some(work);
            running.context.guard(|| {
                if let Some(work) = work.take() {
                    work(running);
                }
            });
        }
    }
}

/// The module lives as long as the app, so this is where local data still being written is
/// waited for before the process ends.
impl Drop for HttpClientModule {
    fn drop(&mut self) {
        self.saves.wait();
    }
}

impl Module for HttpClientModule {
    fn id(&self) -> ModuleId {
        ModuleId::HttpClient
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
            stored: RefCell::new(settings.http_client.clone()),
            window: RefCell::new(None),
        });
        ACTIVE.set(Rc::downgrade(&running));
        self.running = Some(running);
        Ok(())
    }

    /// Closes the window, which cancels the requests, and ends the threads.
    fn stop(&mut self) {
        let Some(running) = self.running.take() else {
            return;
        };
        ACTIVE.set(Weak::new());
        running.close();
    }

    fn on_action(&mut self, action: &str) {
        match action {
            OPEN => self.act(Running::show),
            FORGET_SECRETS => self.act(|running| running.forget(Forget::Secrets)),
            FORGET_ALLOWED => self.act(|running| running.forget(Forget::Allowed)),
            FORGET_CERTIFICATE_EXCEPTIONS => {
                self.act(|running| running.forget(Forget::CertificateExceptions));
            }
            _ => tracing::warn!("unknown HTTP Client action"),
        }
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.act(|running| {
            *running.stored.borrow_mut() = settings.http_client.clone();
            let appearance = running.context.appearance();
            if let Some(window) = running.window.borrow().as_ref() {
                window.set_appearance(&appearance);
                window.settings_changed(&settings.http_client);
            }
        });
    }

    fn on_system_event(&mut self, event: SystemEvent) {
        if event != SystemEvent::SettingsChanged {
            return;
        }
        self.act(|running| {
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
impl HttpClientModule {
    /// With a desktop that records instead of acting.
    fn with_desktop(desktop: Rc<crate::window::fake::Fake>) -> Self {
        Self {
            bindings: |_| Vec::new(),
            running: None,
            make_desktop: Box::new(move |_| Ok(desktop.clone())),
            saves: live::Saves::default(),
        }
    }
}
