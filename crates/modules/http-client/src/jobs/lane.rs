//! A thread that runs what it is sent, in order. Dropping it waits a short while for it.

use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub(crate) type Job = Box<dyn FnOnce() + Send>;

/// Longest a stop waits for one thread: the UI thread must not stand still.
pub(crate) const STOP_WAIT: Duration = Duration::from_millis(100);

pub(crate) struct Lane {
    jobs: Option<mpsc::Sender<Job>>,
    finished: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Lane {
    pub(crate) fn start(name: &str) -> io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (done, finished) = mpsc::channel();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            for job in queue {
                // one job's panic does not end the thread
                if catch_unwind(AssertUnwindSafe(job)).is_err() {
                    tracing::error!("an HTTP Client job crashed");
                }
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

    pub(crate) fn run(&self, job: Job) {
        if !self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok())
        {
            tracing::error!("an HTTP Client thread is gone");
        }
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.jobs = None;
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            tracing::info!("an HTTP Client thread is left to finish");
        } else if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
