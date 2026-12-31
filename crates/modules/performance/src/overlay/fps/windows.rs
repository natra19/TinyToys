//! The real world behind the capture: the clock, a one-shot timer, the process snapshot and
//! PresentMon.

use std::rc::Rc;
use std::time::{Duration, Instant};

use tt_win::fps_capture::{Capture, CaptureError};
use tt_win::process::Snapshot;

use super::{Capturer, Host, OnEvent};

pub(crate) struct PresentMon;

impl Capturer for PresentMon {
    fn clean_up(&mut self) {
        // a test must not end the session of the user's own app
        if cfg!(test) {
            return;
        }
        // without the group in the token Windows refuses the stop
        if tt_win::fps_access::read().is_ok_and(|membership| membership.in_token) {
            tt_win::fps_capture::stop_leftover_session();
        }
    }

    fn start(&mut self, pid: u32, on_event: OnEvent) -> Result<Box<dyn Send>, CaptureError> {
        let capture = Capture::start(pid, on_event)?;
        Ok(Box::new(capture))
    }
}

pub(crate) struct WindowsHost {
    snapshot: Snapshot,
    timer: slint::Timer,
    wake: Rc<dyn Fn()>,
}

impl WindowsHost {
    /// `wake` is called on the UI thread when the timer fires.
    pub(crate) fn new(wake: impl Fn() + 'static) -> Self {
        Self {
            snapshot: Snapshot::default(),
            timer: slint::Timer::default(),
            wake: Rc::new(wake),
        }
    }
}

impl Host for WindowsHost {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn image_name(&mut self, pid: u32) -> String {
        match self.snapshot.take() {
            Ok(records) => records
                .into_iter()
                .find(|record| record.identity.pid == pid)
                .map(|record| record.name)
                .unwrap_or_default(),
            Err(error) => {
                tracing::warn!(%error, "no process snapshot for the FPS target");
                String::new()
            }
        }
    }

    fn wake_after(&mut self, after: Option<Duration>) {
        let Some(after) = after else {
            self.timer.stop();
            return;
        };
        let wake = self.wake.clone();
        self.timer
            .start(slint::TimerMode::SingleShot, after, move || wake());
    }
}
