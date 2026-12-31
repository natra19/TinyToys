//! The one worker thread.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use super::{Files, Job, Out};
use crate::clipboard::System;
use crate::engine::Io;

/// How long a stop waits for the thread to end.
const STOP_WAIT: Duration = Duration::from_secs(1);

pub(crate) struct Thread {
    jobs: Option<mpsc::Sender<Job>>,
    replies: mpsc::Receiver<Out>,
    finished: mpsc::Receiver<()>,
}

impl Thread {
    /// `wake` is called on the worker after each reply is queued.
    pub(crate) fn start<C: System + 'static>(
        mut files: Files<C>,
        wake: impl Fn() + Send + 'static,
    ) -> std::io::Result<Thread> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (out, replies) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        thread::Builder::new()
            .name("tt-desk-notes".into())
            .spawn(move || {
                for job in queue {
                    if out.send(files.run(job)).is_ok() {
                        wake();
                    }
                }
                drop(files);
                let _ = done.send(());
            })?;
        Ok(Thread {
            jobs: Some(jobs),
            replies,
            finished,
        })
    }
}

impl Io for Thread {
    fn post(&mut self, job: Job) {
        let sent = self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok());
        if !sent {
            tracing::error!("the Desk Notes worker is gone");
        }
    }

    fn wait(&mut self, timeout: Duration) -> Option<Out> {
        self.replies.recv_timeout(timeout).ok()
    }
}

impl Drop for Thread {
    fn drop(&mut self) {
        self.jobs = None;
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            tracing::warn!("the Desk Notes worker did not finish in time");
        }
    }
}

#[cfg(test)]
mod tests;
