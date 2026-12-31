//! The entry points, and what outlives one opening: the first import, the icon cache and
//! launches that are still running.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Instant;

use tt_core::quick_access::text;
use tt_win::shell_items::{LaunchFailure, ShellTarget};

use crate::desktop::{Desktop, System};
use crate::history::History;
use crate::host::Host;
use crate::import;
use crate::session::{Close, Session};
use crate::view::Cache;

thread_local! {
    /// Where the jobs posted by workers arrive: they cannot carry an `Rc`.
    static LIVE: RefCell<Weak<Inner>> = const { RefCell::new(Weak::new()) };
}

/// A job for the UI thread that needs the popup.
pub(crate) type Delivery = Box<dyn FnOnce(&Rc<Inner>) + Send>;

pub(crate) struct Inner {
    pub(crate) host: Rc<dyn Host>,
    pub(crate) desktop: Rc<dyn Desktop>,
    session: RefCell<Option<Rc<Session>>>,
    /// The first import from Start is running.
    pub(crate) importing: Cell<bool>,
    /// Shell icons by target and physical size, while the app runs.
    pub(crate) icons: RefCell<Cache>,
    /// The starts of apps that Recent remembers.
    pub(crate) history: Arc<History>,
    /// The `Recent` setting, as last known.
    pub(crate) recent_on: Cell<bool>,
    /// Numbers openings and launches, so that late results find their owner or none.
    serial: Cell<u64>,
}

impl Inner {
    pub(crate) fn next_serial(&self) -> u64 {
        self.serial.set(self.serial.get() + 1);
        self.serial.get()
    }

    pub(crate) fn session(&self) -> Option<Rc<Session>> {
        self.session.borrow().clone()
    }

    /// The open popup, if it is still the opening `id`.
    pub(crate) fn session_of(&self, id: u64) -> Option<Rc<Session>> {
        self.session().filter(|session| session.id() == id)
    }

    pub(crate) fn forget(&self, id: u64) -> Option<Rc<Session>> {
        let mut slot = self.session.borrow_mut();
        if slot.as_ref().is_some_and(|session| session.id() == id) {
            slot.take()
        } else {
            None
        }
    }

    /// A function any thread may call to run a job here.
    pub(crate) fn relay(&self) -> impl Fn(Delivery) + Send + Sync + Clone + 'static {
        let post = self.desktop.poster();
        move |job: Delivery| {
            post(Box::new(move || {
                let inner = LIVE.with(|live| live.borrow().upgrade());
                if let Some(inner) = inner {
                    inner.contained(|| job(&inner));
                }
            }));
        }
    }

    /// A panic closes the popup and leaves the app running.
    pub(crate) fn contained(&self, run: impl FnOnce()) {
        if catch_unwind(AssertUnwindSafe(run)).is_err() {
            tracing::error!("Quick Access failed");
            let session = self
                .session
                .try_borrow_mut()
                .ok()
                .and_then(|mut s| s.take());
            if let Some(session) = session {
                // whatever it was doing may be half done: only get the window off the screen
                let _ = catch_unwind(AssertUnwindSafe(|| session.abandon()));
            }
        }
    }

    /// A launch answered. The popup that asked may be gone by now.
    pub(crate) fn launched(
        self: &Rc<Self>,
        ticket: u64,
        name: &str,
        result: Result<(), LaunchFailure>,
    ) {
        if let Some(session) = self.session()
            && session.awaits(ticket)
        {
            return session.launched(result);
        }
        match result {
            Ok(()) | Err(LaunchFailure::Cancelled) => {}
            Err(LaunchFailure::NotFound) => self.host.notice(text::missing_title(name)),
            Err(LaunchFailure::Failed(error)) => {
                self.host.notice(text::launch_failed(name, error));
            }
        }
    }

    /// Remembers that an app was started, unless Recent is off.
    pub(crate) fn record(&self, target: &ShellTarget) {
        let ShellTarget::App(app_id) = target else {
            return;
        };
        if !self.recent_on.get() {
            return;
        }
        let (history, folder) = (self.history.clone(), self.host.data_dir());
        let (generation, app_id) = (history.generation(), app_id.clone());
        self.desktop.spawn(Box::new(move || {
            let written = history.update(&folder, generation, |launches| {
                Session::recorded(launches, &app_id);
            });
            if let Err(error) = written {
                tracing::warn!(kind = ?error.kind(), "the history was not saved");
            }
        }));
    }

    /// Makes the first layout on a worker; an open popup shows it when it is there. Does
    /// nothing when there is a layout, or while this is already running.
    pub(crate) fn start_import(&self) {
        if self.importing.replace(true) {
            return;
        }
        let folder = self.host.data_dir();
        let (shell, relay) = (self.desktop.shell(), self.relay());
        self.desktop.spawn(Box::new(move || {
            let notice = import::first_run(&folder, shell.as_ref());
            relay(Box::new(move |inner| {
                inner.importing.set(false);
                if let Some(notice) = notice {
                    inner.host.notice(notice.to_owned());
                }
                if let Some(session) = inner.session() {
                    session.reload();
                }
            }));
        }));
    }

    fn open(self: &Rc<Self>, pressed_at: Instant) {
        if self.session.borrow().is_some() {
            return;
        }
        match Session::open(self, pressed_at) {
            Ok(session) => {
                *self.session.borrow_mut() = Some(session.clone());
                session.load();
            }
            Err(error) => {
                tracing::warn!(%error, "Quick Access did not open");
                self.host.notice(text::OPEN_FAILED.to_owned());
            }
        }
    }
}

/// The popup of the app. Dropping it closes the popup.
pub struct QuickAccess {
    inner: Rc<Inner>,
}

impl QuickAccess {
    pub fn new(host: Rc<dyn Host>) -> Self {
        Self::with_desktop(host, Rc::new(System))
    }

    pub(crate) fn with_desktop(host: Rc<dyn Host>, desktop: Rc<dyn Desktop>) -> Self {
        let inner = Rc::new(Inner {
            host,
            desktop,
            session: RefCell::default(),
            importing: Cell::new(false),
            icons: RefCell::default(),
            history: Arc::default(),
            recent_on: Cell::new(true),
            serial: Cell::new(0),
        });
        LIVE.with(|live| *live.borrow_mut() = Rc::downgrade(&inner));
        Self { inner }
    }

    #[cfg(test)]
    pub(crate) fn inner(&self) -> &Rc<Inner> {
        &self.inner
    }

    pub fn is_open(&self) -> bool {
        self.inner.session.borrow().is_some()
    }

    /// Call once when the app starts: with no layout yet, it is made from Start's pins, so
    /// that the first opening is instant.
    pub fn prepare(&self) {
        self.inner.contained(|| self.inner.start_import());
    }

    /// Does nothing while the popup is open. `pressed_at` is when the request arrived.
    pub fn open(&self, pressed_at: Instant) {
        self.inner.contained(|| self.inner.open(pressed_at));
    }

    /// Opens the popup and adds what Start has pinned and the layout lacks.
    pub fn open_and_import(&self, pressed_at: Instant) {
        self.open(pressed_at);
        self.inner.contained(|| {
            if let Some(session) = self.inner.session() {
                session.import_when_loaded();
            }
        });
    }

    /// The settings page changed `Recent`. Off deletes the saved history.
    pub fn recent_changed(&self, on: bool) {
        self.inner.contained(|| {
            self.inner.recent_on.set(on);
            if on {
                return;
            }
            if let Some(session) = self.inner.session() {
                session.close(Close::Keep);
            }
            let history = self.inner.history.clone();
            let folder = self.inner.host.data_dir();
            history.forget_pending();
            let relay = self.inner.relay();
            self.inner.desktop.spawn(Box::new(move || {
                if history.replace(&folder, &[]).is_err() {
                    relay(Box::new(|inner| {
                        inner.host.notice(text::RECENT_OFF_CLEAR_FAILED.to_owned());
                    }));
                }
            }));
        });
    }

    /// The hotkey.
    pub fn toggle(&self, pressed_at: Instant) {
        self.inner.contained(|| match self.inner.session() {
            Some(session) => session.close(Close::Restore),
            None => self.inner.open(pressed_at),
        });
    }

    /// Closes and gives the focus back to the window that was in front.
    pub fn close(&self) {
        self.inner.contained(|| {
            if let Some(session) = self.inner.session() {
                session.close(Close::Restore);
            }
        });
    }
}

impl Drop for QuickAccess {
    fn drop(&mut self) {
        if let Some(session) = self.inner.session() {
            session.close(Close::Keep);
        }
    }
}
