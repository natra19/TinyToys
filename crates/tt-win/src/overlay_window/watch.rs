//! A thread that reports changes of the foreground window and of the session lock.
//!
//! Event hooks only, out of context; the one timer is a one-shot that gathers a burst of
//! events. Location and size are listened to for the thread of the foreground window only.

mod worker;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

use super::facts::ForegroundFacts;
use crate::handle::hwnd;

/// Longest a caller waits for the thread to start or stop.
const THREAD_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatchEvent {
    /// Another window came to the front, or the facts about it changed.
    Foreground(ForegroundFacts),
    Locked(bool),
}

#[derive(Debug, thiserror::Error)]
pub enum WatchError {
    #[error("the watching thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the foreground window cannot be watched: {0}")]
    Setup(windows::core::Error),
    #[error("the watching thread did not answer")]
    NoAnswer,
}

/// The number of window event hooks of this process.
#[cfg(feature = "test-support")]
pub fn live_hooks() -> usize {
    crate::win_event::LIVE.load(Ordering::SeqCst)
}

type Notify = Box<dyn Fn(WatchEvent) + Send>;

/// Handle to the watching thread. Dropping it removes the hooks and ends the thread; nothing
/// is reported afterwards.
pub struct Watcher {
    window: isize,
    stopped: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
    done: mpsc::Receiver<()>,
}

impl Watcher {
    /// Reports the facts once at the start, then on changes. `notify` runs on the watching
    /// thread, must return quickly and must not drop this value.
    pub fn start(notify: impl Fn(WatchEvent) + Send + 'static) -> Result<Self, WatchError> {
        let (ready, started) = mpsc::sync_channel(1);
        let (finished, done) = mpsc::sync_channel(1);
        let stopped = Arc::new(AtomicBool::new(false));
        let flag = stopped.clone();
        let notify: Notify = Box::new(move |event| {
            if !flag.load(Ordering::SeqCst) {
                notify(event);
            }
        });
        let thread = thread::Builder::new()
            .name("tt-overlay-watch".into())
            .spawn(move || {
                worker::run(notify, &ready);
                // The receiver is gone when nobody waits for the end.
                let _ = finished.send(());
            })?;
        let window = started
            .recv_timeout(THREAD_TIMEOUT)
            .map_err(|_| WatchError::NoAnswer)?
            .map_err(WatchError::Setup)?;
        Ok(Self {
            window,
            stopped,
            thread: Some(thread),
            done,
        })
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        // SAFETY: a message without pointers. It fails only if the window is gone.
        let _ = unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        if self.done.recv_timeout(THREAD_TIMEOUT).is_err() {
            tracing::warn!("the overlay watching thread did not stop in time");
            return;
        }
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the overlay watching thread panicked");
        }
    }
}
