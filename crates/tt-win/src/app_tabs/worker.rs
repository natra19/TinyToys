//! Off-UI-thread execution with cancellation and per-process hang containment.
//!
//! Each query runs on a short-lived worker thread that exits as soon as the call
//! finishes, leaving zero idle threads or COM objects. A hung process can tie up at
//! most one thread; further queries for that process or window are refused immediately
//! until the hung call returns, while other processes remain unblocked. Closing or
//! quitting never joins these threads.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use super::StartRead;

/// Maximum sleep slice while waiting on the condvar so external `CancelToken::cancel()`
/// calls (which do not hold the tracker lock) are noticed promptly.
const WAIT_POLL_SLICE: Duration = Duration::from_millis(10);

static GLOBAL_TRACKER: LazyLock<Tracker> = LazyLock::new(Tracker::new);

pub(crate) fn global() -> &'static Tracker {
    &GLOBAL_TRACKER
}

/// Token used to cancel an in-flight tab read or selection and drop late results.
#[derive(Clone)]
pub struct CancelToken {
    inner: Arc<CancelInner>,
}

struct CancelInner {
    cancelled: AtomicBool,
    deadline: Option<Instant>,
    parent: Option<Arc<CancelInner>>,
}

impl CancelInner {
    fn is_cancelled(&self) -> bool {
        if self.cancelled.load(Ordering::SeqCst) {
            return true;
        }
        if self
            .deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            return true;
        }
        self.parent
            .as_ref()
            .is_some_and(|parent| parent.is_cancelled())
    }

    fn deadline(&self) -> Option<Instant> {
        match (
            self.deadline,
            self.parent.as_ref().and_then(|parent| parent.deadline()),
        ) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    }
}

impl CancelToken {
    /// Creates a token with no automatic deadline. Results remain deliverable while
    /// the caller waits, until [`cancel`](Self::cancel) is called.
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(CancelInner {
                cancelled: AtomicBool::new(false),
                deadline: None,
                parent: None,
            }),
        }
    }

    /// Creates a token that automatically cancels once `limit` has elapsed.
    #[must_use]
    pub fn with_limit(limit: Duration) -> Self {
        Self {
            inner: Arc::new(CancelInner {
                cancelled: AtomicBool::new(false),
                deadline: Instant::now().checked_add(limit),
                parent: None,
            }),
        }
    }

    /// Creates a derived token that cancels whenever either this token or the child
    /// itself is cancelled, without mutating this token when the child is cancelled.
    pub(crate) fn child(&self) -> Self {
        Self {
            inner: Arc::new(CancelInner {
                cancelled: AtomicBool::new(false),
                deadline: None,
                parent: Some(Arc::clone(&self.inner)),
            }),
        }
    }

    /// Marks the operation cancelled so any late result is dropped and any pending
    /// tab switch is skipped.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
    }

    /// True if [`cancel`](Self::cancel) was called or the optional limit has elapsed.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.inner.is_cancelled()
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.inner.deadline()
    }
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for CancelToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancelToken")
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

#[derive(Default)]
struct TrackerState {
    busy_pids: HashSet<u32>,
    busy_windows: HashSet<isize>,
    next_select_seq: u64,
    /// Latest select `(seq, effective_token)` registered for each PID (waiting or running).
    latest_select_pid: HashMap<u32, (u64, CancelToken)>,
    /// Latest select `(seq, effective_token)` registered for each window (waiting or running).
    latest_select_window: HashMap<isize, (u64, CancelToken)>,
    /// Number of selects waiting for each PID/window so reads never jump ahead of a select.
    waiting_select_pids: HashMap<u32, usize>,
    waiting_select_windows: HashMap<isize, usize>,
}

impl TrackerState {
    fn dec_waiting(&mut self, pid: u32, window: isize) {
        if let Some(count) = self.waiting_select_pids.get_mut(&pid) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.waiting_select_pids.remove(&pid);
            }
        }
        if let Some(count) = self.waiting_select_windows.get_mut(&window) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.waiting_select_windows.remove(&window);
            }
        }
    }

    fn clear_latest_if(&mut self, pid: u32, window: isize, seq: u64) {
        if self
            .latest_select_pid
            .get(&pid)
            .is_some_and(|(s, _)| *s == seq)
        {
            self.latest_select_pid.remove(&pid);
        }
        if self
            .latest_select_window
            .get(&window)
            .is_some_and(|(s, _)| *s == seq)
        {
            self.latest_select_window.remove(&window);
        }
    }
}

/// Tracks active and stuck calls per process and per window.
#[derive(Clone, Default)]
pub(crate) struct Tracker {
    state: Arc<(Mutex<TrackerState>, Condvar)>,
}

struct SlotGuard {
    state: Arc<(Mutex<TrackerState>, Condvar)>,
    pid: u32,
    window: isize,
    select_seq: Option<u64>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.state;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.busy_pids.remove(&self.pid);
        guard.busy_windows.remove(&self.window);
        if let Some(seq) = self.select_seq {
            guard.clear_latest_if(self.pid, self.window, seq);
        }
        cvar.notify_all();
    }
}

struct WaitGuard {
    state: Arc<(Mutex<TrackerState>, Condvar)>,
    pid: u32,
    window: isize,
    seq: u64,
    waiting: bool,
}

impl Drop for WaitGuard {
    fn drop(&mut self) {
        if !self.waiting {
            return;
        }
        let (lock, cvar) = &*self.state;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.dec_waiting(self.pid, self.window);
        guard.clear_latest_if(self.pid, self.window, self.seq);
        cvar.notify_all();
    }
}

impl Tracker {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn try_acquire_read(&self, pid: u32, window: isize) -> Option<SlotGuard> {
        let (lock, _) = &*self.state;
        let mut guard = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard.busy_pids.contains(&pid)
            || guard.busy_windows.contains(&window)
            || guard.waiting_select_pids.contains_key(&pid)
            || guard.waiting_select_windows.contains_key(&window)
        {
            return None;
        }
        guard.busy_pids.insert(pid);
        guard.busy_windows.insert(window);
        Some(SlotGuard {
            state: Arc::clone(&self.state),
            pid,
            window,
            select_seq: None,
        })
    }

    /// Spawns a throwaway worker thread for a tab read on `(pid, window)` if neither is busy
    /// and no tab switch is waiting for them.
    ///
    /// Releases the per-process/window slot *before* invoking `on_done` so callers can
    /// issue a follow-up request from inside the callback without seeing a stale busy
    /// state.
    pub(crate) fn run_read_async<T: Send + 'static>(
        &self,
        pid: u32,
        window: isize,
        token: CancelToken,
        job: impl FnOnce(&CancelToken) -> T + Send + 'static,
        on_done: impl FnOnce(T) + Send + 'static,
    ) -> StartRead {
        if token.is_cancelled() {
            return StartRead::NotPossible;
        }
        let Some(slot) = self.try_acquire_read(pid, window) else {
            return StartRead::Busy;
        };
        let spawned = thread::Builder::new()
            .name("tt-app-tabs".into())
            .spawn(move || {
                let outcome = if token.is_cancelled() {
                    None
                } else {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&token))).ok()
                };
                // Free the slot before waking the caller or running its callback.
                drop(slot);
                if let Some(value) = outcome
                    && !token.is_cancelled()
                {
                    on_done(value);
                }
            });
        if spawned.is_err() {
            // `slot` was moved into the closure and dropped by `spawn` on failure.
            return StartRead::NotPossible;
        }
        StartRead::Started
    }

    /// Spawns a worker thread for a tab switch on `(pid, window)` without blocking the caller.
    ///
    /// If the process or window is currently busy (e.g. a cancelled read is still winding
    /// down), the worker thread waits on a condition variable up to `token`'s deadline,
    /// ahead of any new reads. If another select arrives for the same process or window,
    /// the older select is cancelled so the last select wins.
    pub(crate) fn run_select_async<T: Send + 'static>(
        &self,
        pid: u32,
        window: isize,
        token: CancelToken,
        job: impl FnOnce(&CancelToken) -> T + Send + 'static,
        on_done: impl FnOnce(T) + Send + 'static,
    ) -> bool {
        if token.is_cancelled() {
            return false;
        }
        let effective = token.child();
        let seq = {
            let (lock, cvar) = &*self.state;
            let mut guard = lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            guard.next_select_seq = guard.next_select_seq.wrapping_add(1);
            let seq = guard.next_select_seq;
            // Supersede any earlier waiting or running select for the same process or window.
            if let Some((_, prev)) = guard
                .latest_select_pid
                .insert(pid, (seq, effective.clone()))
            {
                prev.cancel();
            }
            if let Some((_, prev)) = guard
                .latest_select_window
                .insert(window, (seq, effective.clone()))
            {
                prev.cancel();
            }
            *guard.waiting_select_pids.entry(pid).or_insert(0) += 1;
            *guard.waiting_select_windows.entry(window).or_insert(0) += 1;
            cvar.notify_all();
            seq
        };

        let mut wait_guard = WaitGuard {
            state: Arc::clone(&self.state),
            pid,
            window,
            seq,
            waiting: true,
        };
        let state = Arc::clone(&self.state);
        let spawned = thread::Builder::new()
            .name("tt-app-tabs-select".into())
            .spawn(move || {
                let slot = {
                    let (lock, cvar) = &*state;
                    let mut guard = lock
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    loop {
                        if effective.is_cancelled() {
                            break None;
                        }
                        if !guard.busy_pids.contains(&pid) && !guard.busy_windows.contains(&window)
                        {
                            guard.busy_pids.insert(pid);
                            guard.busy_windows.insert(window);
                            guard.dec_waiting(pid, window);
                            wait_guard.waiting = false;
                            break Some(SlotGuard {
                                state: Arc::clone(&state),
                                pid,
                                window,
                                select_seq: Some(seq),
                            });
                        }
                        let wait_for = match effective.deadline() {
                            Some(deadline) => {
                                let now = Instant::now();
                                if now >= deadline {
                                    break None;
                                }
                                deadline.saturating_duration_since(now).min(WAIT_POLL_SLICE)
                            }
                            None => WAIT_POLL_SLICE,
                        };
                        let (next_guard, _) = cvar
                            .wait_timeout(guard, wait_for)
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        guard = next_guard;
                    }
                };
                drop(wait_guard);
                let Some(slot) = slot else {
                    return;
                };
                let outcome = if effective.is_cancelled() {
                    None
                } else {
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&effective))).ok()
                };
                // Free the slot before running the callback.
                drop(slot);
                if let Some(value) = outcome
                    && !effective.is_cancelled()
                {
                    on_done(value);
                }
            });
        spawned.is_ok()
    }

    /// Runs a read `job` on a worker thread and waits at most `timeout`.
    ///
    /// Never waits for a stuck thread after `timeout`; marks the token cancelled so the
    /// late result is dropped.
    pub(crate) fn run_sync<T: Send + 'static>(
        &self,
        pid: u32,
        window: isize,
        timeout: Duration,
        job: impl FnOnce(&CancelToken) -> T + Send + 'static,
    ) -> Option<T> {
        let token = CancelToken::new();
        let (tx, rx) = mpsc::sync_channel(1);
        let started = self.run_read_async(pid, window, token.clone(), job, move |value| {
            let _ = tx.send(value);
        });
        if started != StartRead::Started {
            return None;
        }
        match rx.recv_timeout(timeout) {
            Ok(value) => Some(value),
            Err(_) => {
                token.cancel();
                rx.try_recv().ok()
            }
        }
    }

    /// Runs a select `job` on a worker thread, waiting for the slot and result up to `timeout`.
    pub(crate) fn run_select_sync<T: Send + 'static>(
        &self,
        pid: u32,
        window: isize,
        timeout: Duration,
        job: impl FnOnce(&CancelToken) -> T + Send + 'static,
    ) -> Option<T> {
        let token = CancelToken::with_limit(timeout);
        let (tx, rx) = mpsc::sync_channel(1);
        let started = self.run_select_async(pid, window, token.clone(), job, move |value| {
            let _ = tx.send(value);
        });
        if !started {
            return None;
        }
        match rx.recv_timeout(timeout) {
            Ok(value) => Some(value),
            Err(_) => {
                token.cancel();
                rx.try_recv().ok()
            }
        }
    }
}
