//! [`Switcher`]: the entry point of the app, and the loop between the session and the window.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use slint::Timer;
use tt_core::Hotkey;
use tt_core::switcher::{Event, Open, Session};
use tt_ui::apply_theme;
use tt_win::window_style::Rect;

use crate::Host;
use crate::preview::Preview;
use crate::system::{Live, Loaded, System};
use crate::ui::{SwitcherWindow, Tokens};
use crate::view::View;

mod effects;
mod input;
mod opening;

/// The window switcher. Make one for the life of the app; while closed it holds nothing.
pub struct Switcher(pub(crate) Rc<Inner>);

pub(crate) struct Inner {
    pub(crate) host: Rc<dyn Host>,
    pub(crate) system: Rc<dyn System>,
    pub(crate) current: RefCell<Option<Rc<Opening>>>,
}

/// One opening, from the hotkey to the close.
pub(crate) struct Opening {
    pub(crate) ui: SwitcherWindow,
    pub(crate) session: RefCell<Session>,
    pub(crate) view: RefCell<View>,
    pub(crate) preview: RefCell<Preview>,
    pub(crate) handle: Cell<Option<isize>>,
    /// Painted: uncloaked.
    pub(crate) revealed: Cell<bool>,
    /// Events that arrived while another one was being carried out.
    queue: RefCell<VecDeque<Event>>,
    running: Cell<bool>,
    /// The window in front when the switcher opened.
    pub(crate) original: isize,
    pub(crate) chord: Hotkey,
    /// Physical px.
    pub(crate) at: Rect,
    pub(crate) motion: bool,
    pub(crate) paint_timer: Timer,
    pub(crate) retry_timer: Timer,
    pub(crate) composing: Cell<bool>,
    /// Filled by the worker; it goes with the opening, so late results are dropped.
    pub(crate) inbox: Arc<Mutex<Vec<Loaded>>>,
}

impl Switcher {
    pub fn new(host: Rc<dyn Host>) -> Self {
        Self::with(host, Rc::new(Live))
    }

    pub(crate) fn with(host: Rc<dyn Host>, system: Rc<dyn System>) -> Self {
        Self(Rc::new(Inner {
            host,
            system,
            current: RefCell::new(None),
        }))
    }

    /// A press or repeat of one of the three hotkeys: opens, or moves in the open window.
    /// `chord` is the registered forward hotkey, `at` when Windows delivered the press.
    pub fn press(&self, open: Open, chord: Hotkey, at: Instant) {
        self.0.guard(|inner| match inner.current() {
            Some(opening) => inner.feed(&opening, Event::Hotkey(open)),
            None => inner.open(open, chord, at),
        });
    }

    /// Closes and gives the focus back to the window it was opened from: for the Quick
    /// Access hotkey.
    pub fn cancel(&self) {
        self.0.guard(|inner| {
            if let Some(opening) = inner.current() {
                inner.feed(&opening, Event::Escape);
            }
        });
    }

    /// Closes without moving the focus: the switcher is turned off or the app quits.
    pub fn close(&self) {
        self.0.guard(|inner| {
            if let Some(opening) = inner.current() {
                inner.close(&opening);
            }
        });
    }

    pub fn is_open(&self) -> bool {
        self.0.current().is_some()
    }

    /// The handle of the open window, so that other popups can leave it out.
    pub fn window(&self) -> Option<isize> {
        self.0.current().and_then(|opening| opening.handle.get())
    }

    /// The theme or the accent changed.
    pub fn appearance_changed(&self) {
        self.0.guard(|inner| {
            if let Some(opening) = inner.current() {
                apply_theme!(&opening.ui, &inner.host.appearance());
            }
        });
    }
}

impl Drop for Switcher {
    fn drop(&mut self) {
        self.close();
    }
}

impl Inner {
    pub(crate) fn current(&self) -> Option<Rc<Opening>> {
        self.current.borrow().clone()
    }

    /// Every way in from outside: a panic closes the switcher and leaves the app running.
    pub(crate) fn guard(self: &Rc<Self>, run: impl FnOnce(&Rc<Self>)) {
        if catch_unwind(AssertUnwindSafe(|| run(self))).is_ok() {
            return;
        }
        tracing::error!("the window switcher failed and was closed");
        let opening = self
            .current
            .try_borrow_mut()
            .ok()
            .and_then(|mut current| current.take());
        if let Some(opening) = opening {
            self.dispose_later(opening);
        }
    }

    /// Gives the session an event and carries out what it asks for, one event at a time.
    pub(crate) fn feed(self: &Rc<Self>, opening: &Rc<Opening>, event: Event) {
        opening.queue.borrow_mut().push_back(event);
        self.drain(opening);
    }

    fn drain(self: &Rc<Self>, opening: &Rc<Opening>) {
        if opening.running.replace(true) {
            return;
        }
        loop {
            let Some(event) = opening.queue.borrow_mut().pop_front() else {
                break;
            };
            let effects = opening.session.borrow_mut().on(event);
            for effect in effects {
                self.run(opening, effect);
            }
        }
        opening.running.set(false);
    }
}
