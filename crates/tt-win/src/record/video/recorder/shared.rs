//! What the handle and the threads of a recording share, and the watch over a stuck writer.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tt_core::capture::record::queue::{Item, Queue};
use tt_core::capture::record::stop::StopReason;
use tt_core::capture::record::timeline::Timeline;

use crate::record::video::clock;
use crate::record::video::muxer::Picture;

/// A thread stuck in a system call this long ends the recording.
pub(crate) const STALL: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 10 });

/// Ends the recording when the writer is stuck in a call. The outcome is only known to the
/// writer: it reports it when the call returns, however late. If it never does, the part file
/// is left for [`crate::record::video::recover`].
pub(super) fn watch(shared: &Shared, written: &Receiver<()>) {
    let mut told = false;
    while written.recv_timeout(Duration::from_millis(250)) == Err(RecvTimeoutError::Timeout) {
        let stalled = shared.writer_stalled();
        if stalled && !told {
            tracing::warn!("the recording's writer does not answer");
            shared.end(StopReason::Failed);
        }
        told = stalled;
    }
}

/// A block of sound with its media time.
pub(crate) struct Sound {
    pub(crate) samples: Vec<i16>,
    pub(crate) time: Duration,
}

/// What waits for the writer, and how the recording ends.
#[derive(Default)]
pub(crate) struct Waiting {
    pub(crate) queue: Queue<Picture, Sound>,
    /// Set once by whoever ends the recording first: why, and the media time.
    pub(crate) end: Option<(StopReason, Duration)>,
}

#[derive(Default)]
pub(crate) struct Shared {
    waiting: Mutex<Waiting>,
    arrived: Condvar,
    /// `None` until the first frame.
    pub(crate) timeline: Mutex<Option<Timeline>>,
    pub(crate) dropped: AtomicU64,
    /// Since when the writer is inside Media Foundation.
    busy: Mutex<Option<Instant>>,
    /// The recording is to be thrown away, whatever else ends it.
    pub(crate) discard: AtomicBool,
    /// When the capture thread last went round.
    alive: Mutex<Option<Instant>>,
    pub(crate) hardware: AtomicBool,
}

/// A panic elsewhere does not stop the other thread from finishing the file.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    /// Runs a call that may hang, so that [`watch`] can see it.
    pub(crate) fn busy<T>(&self, call: impl FnOnce() -> T) -> T {
        *lock(&self.busy) = Some(Instant::now());
        let result = call();
        *lock(&self.busy) = None;
        result
    }

    pub(super) fn writer_stalled(&self) -> bool {
        lock(&self.busy).is_some_and(|since| since.elapsed() >= STALL)
    }

    /// Ends a recording that never started.
    pub(super) fn abandon(&self) {
        self.discard.store(true, SeqCst);
        self.end(StopReason::Discard);
    }

    pub(crate) fn beat(&self) {
        *lock(&self.alive) = Some(Instant::now());
    }

    pub(crate) fn capture_stalled(&self) -> bool {
        lock(&self.alive).is_some_and(|last| last.elapsed() >= STALL)
    }

    pub(crate) fn waiting(&self) -> MutexGuard<'_, Waiting> {
        lock(&self.waiting)
    }

    pub(crate) fn push(&self, item: Item<Picture, Sound>) {
        let mut waiting = self.waiting();
        if waiting.end.is_some() {
            return;
        }
        let picture = matches!(item, Item::Picture(_));
        if waiting.queue.push(item).is_err() && picture {
            self.dropped.fetch_add(1, SeqCst);
        }
        drop(waiting);
        self.arrived.notify_one();
    }

    pub(crate) fn end(&self, reason: StopReason) {
        let time = lock(&self.timeline)
            .as_ref()
            .map_or(Duration::ZERO, |line| line.elapsed(clock()));
        self.waiting().end.get_or_insert((reason, time));
        self.arrived.notify_one();
    }

    /// The next item, or `None` after `timeout` or when the end is reached.
    pub(crate) fn pop(&self, timeout: Duration) -> Option<Item<Picture, Sound>> {
        let mut waiting = self.waiting();
        if let Some(item) = waiting.queue.pop() {
            return Some(item);
        }
        if waiting.end.is_none() {
            waiting = self
                .arrived
                .wait_timeout(waiting, timeout)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        waiting.queue.pop()
    }
}
