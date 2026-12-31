//! The real clocks, power request and timer; the tests of `module` put fakes in their place.

use std::time::{Duration, SystemTime};

use slint::{Timer, TimerMode};
use tt_core::convert::LocalTime;
use tt_win::power::{PowerError, PowerRequest};

/// Shown by `powercfg /requests`.
const REASON: &str = "TinyToys Awake";

pub(crate) type Held = tt_win::power::Held;

/// How a request for the system, and the screen if wanted, turned out.
pub(crate) enum Hold<H> {
    Full(H),
    /// The system stays awake, the screen may turn off.
    NoScreen(H),
    /// Nothing is held.
    Failed,
}

pub(crate) fn hold(screen: bool) -> Hold<Held> {
    match PowerRequest::new(REASON).and_then(|request| request.set(true, screen)) {
        Ok(held) => Hold::Full(held),
        Err(PowerError::Screen { held, source }) => {
            tracing::warn!(code = source.code().0, "screen request refused");
            Hold::NoScreen(held)
        }
        Err(PowerError::NotHeld(source)) => {
            tracing::warn!(code = source.code().0, "power request refused");
            Hold::Failed
        }
    }
}

pub(crate) fn boot_ms() -> u64 {
    tt_win::clock::since_boot_ms()
}

pub(crate) fn utc() -> SystemTime {
    SystemTime::now()
}

pub(crate) fn local(time: SystemTime) -> Option<LocalTime> {
    tt_win::clock::local_time(time)
}

/// One one-shot timer.
#[derive(Default)]
pub(crate) struct Alarm(Timer);

impl Alarm {
    /// Replaces what was set before.
    pub(crate) fn set(&self, after: Duration, run: impl FnMut() + 'static) {
        self.0.start(TimerMode::SingleShot, after, run);
    }

    pub(crate) fn cancel(&self) {
        self.0.stop();
    }
}
