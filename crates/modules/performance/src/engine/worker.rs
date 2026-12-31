//! A named thread fed through a channel, stopped without making the UI thread wait for it.

use std::cell::RefCell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// Longest a stop waits for the thread. Opening PDH queries or a shell call can take seconds
/// and cannot be cancelled: such a thread is detached and ends itself once the call returns.
const STOP_WAIT: Duration = Duration::from_millis(100);

pub(crate) struct Worker<C> {
    commands: RefCell<Option<Sender<C>>>,
    thread: RefCell<Option<(JoinHandle<()>, Receiver<()>)>>,
    stopped: Arc<AtomicBool>,
}

impl<C: Send + 'static> Worker<C> {
    /// `body` must return when the channel is disconnected, and do nothing more once the flag
    /// is set.
    pub(crate) fn start(
        name: &str,
        body: impl FnOnce(Receiver<C>, &AtomicBool) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (commands, queue) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            body(queue, &flag);
            // nobody waits when the stop gave up
            let _ = done.send(());
        })?;
        Ok(Self {
            commands: RefCell::new(Some(commands)),
            thread: RefCell::new(Some((thread, finished))),
            stopped,
        })
    }

    /// Ignored after [`Worker::stop`].
    pub(crate) fn send(&self, command: C) {
        if let Some(commands) = self.commands.borrow().as_ref()
            && commands.send(command).is_err()
        {
            tracing::error!("a Performance thread is gone");
        }
    }

    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.commands.borrow_mut().take();
        let Some((thread, finished)) = self.thread.borrow_mut().take() else {
            return;
        };
        if finished.recv_timeout(STOP_WAIT) == Err(RecvTimeoutError::Timeout) {
            tracing::info!("a Performance thread is left to finish");
        } else {
            // it has sent its last message, or it panicked
            let _ = thread.join();
        }
    }
}

impl<C> Drop for Worker<C> {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.commands.get_mut().take();
    }
}
