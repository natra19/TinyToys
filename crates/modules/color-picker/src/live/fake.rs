//! Records what the module asked of its threads; the tests answer in their place.

use std::cell::{Cell, RefCell};

use tt_win::screen_pick::PickEvent;

pub(crate) use tt_win::screen_pick::PickError;

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static PICKS: Cell<u32> = const { Cell::new(0) };
    pub(crate) static REFUSE: Cell<bool> = const { Cell::new(false) };
}

fn log(line: String) {
    LOG.with_borrow_mut(|log| log.push(line));
}

/// What was asked since the last call.
pub(crate) fn take() -> Vec<String> {
    LOG.take()
}

pub(crate) struct Pick(u32);

impl Drop for Pick {
    fn drop(&mut self) {
        log(format!("release {}", self.0));
    }
}

pub(crate) fn start_pick(_: impl Fn(PickEvent) + Send + 'static) -> Result<Pick, PickError> {
    if REFUSE.get() {
        return Err(PickError::NoAnswer);
    }
    let number = PICKS.get() + 1;
    PICKS.set(number);
    log(format!("pick {number}"));
    Ok(Pick(number))
}

pub(crate) fn cancel_pick(pick: &Pick) {
    log(format!("cancel {}", pick.0));
}

pub(crate) struct Copier;

impl Copier {
    pub(crate) fn start(_: impl Fn(String, bool) + Send + 'static) -> std::io::Result<Self> {
        Ok(Self)
    }

    pub(crate) fn copy(&self, code: String) {
        log(format!("copy {code}"));
    }
}

impl Drop for Copier {
    fn drop(&mut self) {
        log("copier stopped".to_owned());
    }
}
