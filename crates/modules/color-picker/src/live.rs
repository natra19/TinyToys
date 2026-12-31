//! The real picking thread and the thread that writes the clipboard.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use tt_win::clipboard::{self, READ_TIMEOUT};

use crate::write::arguments;

pub(crate) use tt_win::screen_pick::{Pick, PickError};

/// Longest a stop waits for a write under way: one timeout of the clipboard and a little.
const STOP_WAIT: Duration = Duration::from_millis(2500);

pub(crate) fn start_pick(
    notify: impl Fn(tt_win::screen_pick::PickEvent) + Send + 'static,
) -> Result<Pick, PickError> {
    Pick::start(notify)
}

pub(crate) fn cancel_pick(pick: &Pick) {
    pick.cancel();
}

/// Writes codes in the order asked, so that the last one wins.
pub(crate) struct Copier {
    jobs: Option<mpsc::Sender<String>>,
    finished: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Copier {
    /// `report` runs on the writing thread with the code and whether it is on the clipboard.
    pub(crate) fn start(report: impl Fn(String, bool) + Send + 'static) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<String>();
        let (done, finished) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("tt-color-picker".into())
            .spawn(move || {
                for code in queue {
                    let written = write(&code);
                    report(code, written);
                }
                // nobody waits when the stop gave up
                let _ = done.send(());
            })?;
        Ok(Self {
            jobs: Some(jobs),
            finished,
            thread: Some(thread),
        })
    }

    pub(crate) fn copy(&self, code: String) {
        if !self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(code).is_ok())
        {
            tracing::error!("the Color Picker clipboard thread is gone");
        }
    }
}

impl Drop for Copier {
    fn drop(&mut self) {
        self.jobs = None;
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            tracing::warn!("the Color Picker clipboard thread did not finish in time");
        } else if let Some(thread) = self.thread.take() {
            // it has sent its last message
            let _ = thread.join();
        }
    }
}

fn write(code: &str) -> bool {
    let (items, retention, privacy) = arguments(code);
    clipboard::write(items, retention, &privacy, None, READ_TIMEOUT)
        .inspect_err(|error| tracing::warn!(%error, "the code was not copied"))
        .is_ok()
}
