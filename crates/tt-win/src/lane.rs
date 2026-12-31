//! Containment of calls that can block inside another program.
//!
//! Such a call cannot be cancelled. It runs on a throwaway thread; on timeout the
//! thread is abandoned: it finishes whenever the other program lets it. While one
//! thread of a lane is abandoned, further calls of that lane are refused at once,
//! so stuck threads cannot pile up.

use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

const RUNNING: u8 = 0;
const FINISHED: u8 = 1;
const ABANDONED: u8 = 2;

/// Why a call produced no result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stall {
    /// An earlier call of this lane is still stuck, or no thread could run.
    Busy,
    /// The outcome is unknown: the call may still take effect later.
    Timeout,
}

/// Lets a running job see that nobody waits for it any more.
pub(crate) struct Cancel(Arc<AtomicU8>);

impl Cancel {
    /// Check this right before changing anything.
    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst) == ABANDONED
    }
}

pub(crate) struct Lane {
    thread_name: &'static str,
    stuck: AtomicUsize,
}

impl Lane {
    pub(crate) const fn new(thread_name: &'static str) -> Self {
        Self {
            thread_name,
            stuck: AtomicUsize::new(0),
        }
    }

    /// Runs `job` on its own thread and waits at most `timeout`.
    pub(crate) fn run<T: Send + 'static>(
        &'static self,
        timeout: Duration,
        job: impl FnOnce(&Cancel) -> T + Send + 'static,
    ) -> Result<T, Stall> {
        if self.stuck.load(Ordering::SeqCst) > 0 {
            return Err(Stall::Busy);
        }
        let state = Arc::new(AtomicU8::new(RUNNING));
        let (sender, receiver) = mpsc::sync_channel(1);
        let shared = state.clone();
        thread::Builder::new()
            .name(self.thread_name.into())
            .spawn(move || {
                let cancel = Cancel(shared.clone());
                let result =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&cancel)));
                if let Ok(result) = result {
                    // The receiver is gone when the caller timed out.
                    let _ = sender.send(result);
                }
                if shared.swap(FINISHED, Ordering::SeqCst) == ABANDONED {
                    self.stuck.fetch_sub(1, Ordering::SeqCst);
                }
            })
            .map_err(|_| Stall::Busy)?;
        match receiver.recv_timeout(timeout) {
            Ok(result) => Ok(result),
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(Stall::Busy),
            Err(mpsc::RecvTimeoutError::Timeout) => self.abandon(&state, &receiver),
        }
    }

    fn abandon<T>(&self, state: &AtomicU8, receiver: &mpsc::Receiver<T>) -> Result<T, Stall> {
        self.stuck.fetch_add(1, Ordering::SeqCst);
        let swapped =
            state.compare_exchange(RUNNING, ABANDONED, Ordering::SeqCst, Ordering::SeqCst);
        if swapped.is_err() {
            // It finished between the timeout and here.
            self.stuck.fetch_sub(1, Ordering::SeqCst);
        }
        // A result sent just before the thread marked itself finished still counts.
        receiver.try_recv().map_err(|_| {
            tracing::warn!(
                lane = self.thread_name,
                "abandoned a call that did not answer"
            );
            Stall::Timeout
        })
    }
}

#[cfg(test)]
mod tests;
