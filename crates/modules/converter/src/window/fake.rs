//! A desktop that only records: no clipboard, focus or timer of the machine.

use std::cell::{Cell, RefCell};
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_core::units::Separators;

use super::Desktop;
use crate::ui::ConverterWindow;

/// The wait and what runs after it.
type Armed = (Duration, Box<dyn FnOnce()>);

pub(crate) struct Fake {
    pub(crate) now: Cell<Timestamp>,
    pub(crate) zone: RefCell<TimeZone>,
    pub(crate) separators: Cell<Separators>,
    pub(crate) focused: Cell<bool>,
    pub(crate) log: RefCell<Vec<String>>,
    pub(crate) copies: RefCell<Vec<String>>,
    timer: RefCell<Option<Armed>>,
}

impl Default for Fake {
    fn default() -> Self {
        Self {
            now: Cell::new("2026-12-27T05:00:00Z".parse().expect("time")),
            zone: RefCell::new(TimeZone::UTC),
            separators: Cell::default(),
            focused: Cell::new(true),
            log: RefCell::default(),
            copies: RefCell::default(),
            timer: RefCell::default(),
        }
    }
}

impl Fake {
    /// How long the armed timer waits.
    pub(crate) fn armed(&self) -> Option<Duration> {
        self.timer.borrow().as_ref().map(|(after, _)| *after)
    }

    /// Advances the clock to when the timer is due and fires it.
    pub(crate) fn fire(&self) {
        let (after, run) = self.timer.borrow_mut().take().expect("a timer is armed");
        let now = self.now.get().checked_add(after).expect("in range");
        self.now.set(now);
        run();
    }

    pub(crate) fn last_copy(&self) -> Option<String> {
        self.copies.borrow().last().cloned()
    }

    fn note(&self, what: &str) {
        self.log.borrow_mut().push(what.to_owned());
    }
}

impl Desktop for Fake {
    fn now(&self) -> Timestamp {
        self.now.get()
    }

    fn local_zone(&self) -> TimeZone {
        self.zone.borrow().clone()
    }

    fn separators(&self) -> Separators {
        self.separators.get()
    }

    fn copy(&self, text: String) {
        self.copies.borrow_mut().push(text);
    }

    fn remember_focus(&self) {
        self.note("remember");
    }

    fn return_focus(&self) {
        self.note("return");
    }

    fn has_keyboard(&self, _: &slint::Window) -> bool {
        self.focused.get()
    }

    fn activate(&self, _: &slint::Window) {
        self.note("activate");
        self.focused.set(true);
    }

    fn present(&self, _: &ConverterWindow, _: bool) {
        self.note("present");
    }

    fn retheme(&self, _: &ConverterWindow, _: bool) {
        self.note("retheme");
    }

    fn arm(&self, after: Duration, fire: Box<dyn FnOnce()>) {
        *self.timer.borrow_mut() = Some((after, fire));
    }

    fn disarm(&self) {
        self.timer.borrow_mut().take();
    }
}
