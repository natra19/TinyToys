//! [`Switcher`]: the entry point of the app, and the loop between the session and the window.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use slint::Timer;
use tt_core::Hotkey;
use tt_core::switcher::{Event, Open, PointerGuard, Session};
use tt_ui::apply_theme;
use tt_win::window_style::Rect;

use crate::Host;
use crate::preview::Preview;
use crate::system::{Live, Loaded, System};
use crate::tabs::TabLoader;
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
    pub(crate) tabs: RefCell<TabLoader>,
    pub(crate) handle: Cell<Option<isize>>,
    /// Painted: uncloaked.
    pub(crate) revealed: Cell<bool>,
    /// Events that arrived while another one was being carried out.
    queue: RefCell<VecDeque<Event>>,
    running: Cell<bool>,
    /// Tracks real pointer motion so a resting pointer or reflow never steals selection.
    pub(crate) pointer: RefCell<PointerGuard>,
    /// Latest pointer coordinate inside the popup (logical px) while pointer-active, used to
    /// prevent newly arrived tabs from shifting the row under a resting pointer.
    pub(crate) pointer_pos: Cell<Option<(f32, f32)>>,
    /// True when the latest selection change came from pointer hover (for preview coalescing).
    pub(crate) from_hover: Cell<bool>,
    /// The window in front when the switcher opened.
    pub(crate) original: isize,
    pub(crate) chord: Hotkey,
    /// Physical px.
    pub(crate) at: Rect,
    pub(crate) motion: bool,
    pub(crate) paint_timer: Timer,
    pub(crate) retry_timer: Timer,
    /// 80 ms hover dwell before opening a slim column in `Columns` layout.
    pub(crate) column_open_timer: Timer,
    /// Zero-delay timer that flips newly inserted tab rows from `entered = false` to `true`.
    pub(crate) tab_reveal_timer: Timer,
    /// Single 60 Hz frame clock driving `Columns` card/preview motion and cross-fades;
    /// stopped immediately when settled or closed.
    pub(crate) motion_timer: Timer,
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
            Some(opening) => {
                opening.pointer_pos.set(None);
                inner.flush_deferred_tabs(&opening);
                inner.feed(&opening, Event::Hotkey(open));
            }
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

    pub(crate) fn is_current(&self, opening: &Rc<Opening>) -> bool {
        self.current
            .borrow()
            .as_ref()
            .is_some_and(|current| Rc::ptr_eq(current, opening))
    }

    /// Every way in from outside: a panic closes the switcher and leaves the app running.
    pub(crate) fn guard(self: &Rc<Self>, run: impl FnOnce(&Rc<Self>)) {
        // kept here: a panic while closing comes after `current` was emptied
        let open = self.current.try_borrow().ok().and_then(|c| c.clone());
        if catch_unwind(AssertUnwindSafe(|| run(self))).is_ok() {
            return;
        }
        tracing::error!("the window switcher failed and was closed");
        let opening = self
            .current
            .try_borrow_mut()
            .ok()
            .and_then(|mut current| current.take())
            .or(open);
        if let Some(opening) = opening {
            // Release all DWM thumbnails and cancel any tab reads immediately even on panic.
            if let Ok(mut preview) = opening.preview.try_borrow_mut() {
                preview.release();
            }
            if let Ok(mut tabs) = opening.tabs.try_borrow_mut() {
                tabs.cancel_all();
            }
            opening.paint_timer.stop();
            opening.retry_timer.stop();
            opening.column_open_timer.stop();
            opening.tab_reveal_timer.stop();
            opening.motion_timer.stop();
            self.dispose_later(opening);
        }
    }

    /// Gives the session an event and carries out what it asks for, one event at a time.
    pub(crate) fn feed(self: &Rc<Self>, opening: &Rc<Opening>, event: Event) {
        if !self.is_current(opening) {
            return;
        }
        opening.queue.borrow_mut().push_back(event);
        self.drain(opening);
    }

    fn drain(self: &Rc<Self>, opening: &Rc<Opening>) {
        if opening.running.replace(true) {
            return;
        }
        loop {
            if !self.is_current(opening) {
                opening.queue.borrow_mut().clear();
                break;
            }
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
