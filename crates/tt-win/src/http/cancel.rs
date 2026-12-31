//! Cancelling from another thread.

use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use super::callback::Event;

/// Stops the exchanges it was given to. It stays cancelled; make one per Send.
#[derive(Clone, Debug, Default)]
pub struct Cancel {
    state: Arc<Mutex<State>>,
    /// Every request context holds a clone, so a test can see that all were freed.
    #[cfg(test)]
    pub(super) contexts: Arc<()>,
}

#[derive(Debug, Default)]
struct State {
    cancelled: bool,
    waiting: Vec<Sender<Event>>,
}

impl Cancel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Never blocks on the network. A waiting call returns at once.
    pub fn cancel(&self) {
        let mut state = self.state();
        state.cancelled = true;
        for waiting in state.waiting.drain(..) {
            // The exchange may already be over.
            let _ = waiting.send(Event::Cancel);
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.state().cancelled
    }

    /// Returns false when already cancelled.
    pub(super) fn listen(&self, events: Sender<Event>) -> bool {
        let mut state = self.state();
        if !state.cancelled {
            state.waiting.push(events);
        }
        !state.cancelled
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing can panic while the lock is held.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
