//! On-demand, sequential per-process tab loading for one opening of Quick Switch.
//!
//! Rules:
//! - Never reads at opening, never reads while searching, never reads when `show_tabs` is off
//!   or in `Thumbnails` layout.
//! - Waits 80 ms after the selection or pointer rests on a supported window before starting.
//! - Reads windows of the opened app one after the other (selected window first, then the
//!   remaining supported windows of that app), respecting one query per process.
//! - Cancels in-flight reads immediately on moving to another app, starting search, closing,
//!   or panicking, dropping all late results and private tab titles.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use slint::{Timer, TimerMode};
use tt_core::switcher::{Snapshot, WindowList};
use tt_win::app_tabs::{CancelToken, StartRead};

use crate::system::{Deliver, Loaded, ReadTabs, System, TabToken};

/// Same rest as column hover-open before triggering a background tab read.
const TAB_DWELL: Duration = Duration::from_millis(80);
/// One-shot retry delay when a process slot is still busy (e.g. a cancelled read winding down).
const TAB_RETRY_DELAY: Duration = Duration::from_millis(80);
/// Maximum retries on `StartRead::Busy` before stopping the retry timer.
const MAX_BUSY_RETRIES: u8 = 10;

pub(crate) struct TabLoader {
    enabled: bool,
    /// `window_id -> pid` for every listed window that `app_tabs` supports.
    supported: HashMap<isize, u32>,
    dwell_timer: Timer,
    retry_timer: Timer,
    busy_retries: u8,
    active_app: Option<usize>,
    generation: u64,
    token: CancelToken,
    queue: VecDeque<isize>,
    in_flight: Option<(isize, u32)>,
    fetched: HashSet<isize>,
    /// Opaque `app_tabs::Tab` handles for switching; dropped when the opening closes.
    raw_tabs: HashMap<isize, ReadTabs>,
    /// Tabs that arrived while a resting pointer prevented updating without moving the row
    /// under the pointer; flushed on the next pointer move or selection change.
    deferred: Vec<(isize, ReadTabs)>,
}

impl TabLoader {
    pub(crate) fn new(
        enabled: bool,
        list: &WindowList,
        snapshot: &Snapshot,
        system: &dyn System,
    ) -> Self {
        let mut supported = HashMap::new();
        if enabled {
            for app in &list.apps {
                for w in &app.windows {
                    if let Some(raw) = snapshot.windows.iter().find(|r| r.window == w.id)
                        && let Some(exe) = raw.exe.as_ref().and_then(|p| p.to_str())
                        && system.supports_tabs(exe, &raw.class)
                    {
                        supported.insert(w.id, w.pid);
                    }
                }
            }
        }
        Self {
            enabled,
            supported,
            dwell_timer: Timer::default(),
            retry_timer: Timer::default(),
            busy_retries: 0,
            active_app: None,
            generation: 0,
            token: CancelToken::new(),
            queue: VecDeque::new(),
            in_flight: None,
            fetched: HashSet::new(),
            raw_tabs: HashMap::new(),
            deferred: Vec::new(),
        }
    }

    /// Window count of the largest app in `list` that has at least one tab-capable window
    /// (`0` when `show_tabs` is off or no listed app is tab-capable).
    pub(crate) fn max_app_windows(&self, list: &WindowList) -> usize {
        if !self.enabled || self.supported.is_empty() {
            return 0;
        }
        list.apps
            .iter()
            .filter(|app| {
                app.windows
                    .iter()
                    .any(|w| self.supported.contains_key(&w.id))
            })
            .map(|app| app.windows.len())
            .max()
            .unwrap_or(0)
    }

    /// Cancels in-flight reads and stops dwell/retry timers without dropping `raw_tabs`,
    /// used right before firing `select_tab` so a finishing read frees the process slot.
    pub(crate) fn cancel_reads(&mut self) {
        self.dwell_timer.stop();
        self.retry_timer.stop();
        self.busy_retries = 0;
        self.token.cancel();
    }

    /// Stops all timers, cancels any in-flight read, and drops queued/deferred work.
    pub(crate) fn cancel_all(&mut self) {
        self.dwell_timer.stop();
        self.retry_timer.stop();
        self.busy_retries = 0;
        self.token.cancel();
        self.generation = self.generation.wrapping_add(1);
        self.active_app = None;
        self.queue.clear();
        self.in_flight = None;
        self.deferred.clear();
        self.raw_tabs.clear();
    }

    /// Updates scheduling when selection, open app, reveal state, or search state changes.
    /// Never starts any read synchronously: always waits `TAB_DWELL` (80 ms) before firing
    /// `on_dwell`.
    pub(crate) fn sync_target(
        &mut self,
        revealed: bool,
        searching: bool,
        selected_window: Option<isize>,
        open_app: Option<usize>,
        app_windows: &[isize],
        on_dwell: impl Fn() + 'static,
    ) {
        if !self.enabled || !revealed {
            self.dwell_timer.stop();
            self.retry_timer.stop();
            self.busy_retries = 0;
            return;
        }
        if searching {
            // Search starts no reading of its own and cancels pending reads from before search.
            self.cancel_batch();
            return;
        }
        let Some(target_app) = open_app else {
            self.cancel_batch();
            return;
        };

        let app_changed = self.active_app != Some(target_app);
        if app_changed {
            self.cancel_batch();
            self.active_app = Some(target_app);
        }

        // Build ordered queue for this opened app: selected window first, then the remaining
        // supported unfetched windows of the same app.
        let mut desired: VecDeque<isize> = VecDeque::new();
        if let Some(sel) = selected_window
            && self.is_unread_supported(sel)
            && app_windows.contains(&sel)
        {
            desired.push_back(sel);
        }
        for &w in app_windows {
            if self.is_unread_supported(w) && !desired.contains(&w) {
                desired.push_back(w);
            }
        }
        if let Some((busy_win, _)) = self.in_flight {
            desired.retain(|&w| w != busy_win);
        }

        if desired.is_empty() && self.in_flight.is_none() {
            self.dwell_timer.stop();
            self.retry_timer.stop();
            self.busy_retries = 0;
            self.queue.clear();
            return;
        }

        // Preserve an active dwell or busy-retry timer when an unrelated render (such as an
        // icon arriving) leaves the same target app and queue unchanged.
        if !app_changed
            && self.in_flight.is_none()
            && self.queue == desired
            && (self.retry_timer.running() || self.dwell_timer.running())
        {
            return;
        }

        self.queue = desired;

        // If a query for this same app is already running, let it finish and chain `queue`
        // automatically when it returns.
        if self.in_flight.is_some() {
            self.dwell_timer.stop();
            self.retry_timer.stop();
            self.busy_retries = 0;
            return;
        }

        // Otherwise wait 80 ms on the target before starting the background read.
        self.retry_timer.stop();
        self.busy_retries = 0;
        self.dwell_timer
            .start(TimerMode::SingleShot, TAB_DWELL, on_dwell);
    }

    /// Starts the next queued background tab read for the current app (one query per process).
    ///
    /// On [`StartRead::Busy`], keeps the window at the front of the queue and schedules a
    /// one-shot retry after 80 ms (at most 10 times). On [`StartRead::NotPossible`], marks
    /// the window read with no tabs and moves straight to the next queued window.
    pub(crate) fn start_next(
        &mut self,
        system: &dyn System,
        make_deliver: impl Fn() -> Deliver,
        on_retry: impl Fn() + 'static,
    ) {
        if !self.enabled || self.in_flight.is_some() {
            return;
        }
        self.retry_timer.stop();
        while let Some(&window) = self.queue.front() {
            if !self.is_unread_supported(window) {
                self.queue.pop_front();
                self.busy_retries = 0;
                continue;
            }
            let Some(&pid) = self.supported.get(&window) else {
                self.queue.pop_front();
                self.busy_retries = 0;
                continue;
            };
            let generation = self.generation;
            let token = self.token.clone();
            let deliver = make_deliver();
            match system.read_tabs(
                window,
                token,
                Box::new(move |tabs| {
                    deliver(Loaded::Tabs {
                        window,
                        generation,
                        tabs,
                    });
                }),
            ) {
                StartRead::Started => {
                    self.queue.pop_front();
                    self.busy_retries = 0;
                    self.in_flight = Some((window, pid));
                    return;
                }
                StartRead::Busy => {
                    if self.busy_retries < MAX_BUSY_RETRIES {
                        self.busy_retries += 1;
                        self.retry_timer
                            .start(TimerMode::SingleShot, TAB_RETRY_DELAY, on_retry);
                    }
                    return;
                }
                StartRead::NotPossible => {
                    self.queue.pop_front();
                    self.fetched.insert(window);
                    self.busy_retries = 0;
                }
            }
        }
    }

    /// Processes a completed background read. Returns `Some((window, tabs))` if still current;
    /// drops late/cancelled results cleanly.
    pub(crate) fn on_loaded(
        &mut self,
        window: isize,
        generation: u64,
        tabs: ReadTabs,
    ) -> Option<(isize, ReadTabs)> {
        if !self.enabled || generation != self.generation {
            return None;
        }
        if self.in_flight.is_some_and(|(w, _)| w == window) {
            self.in_flight = None;
        }
        self.fetched.insert(window);
        Some((window, tabs))
    }

    pub(crate) fn has_more_queued(&self) -> bool {
        self.enabled && self.in_flight.is_none() && !self.queue.is_empty()
    }

    pub(crate) fn store_raw(&mut self, window: isize, tabs: ReadTabs) {
        if tabs.items.len() >= 2 {
            self.raw_tabs.insert(window, tabs);
        } else {
            self.raw_tabs.remove(&window);
        }
    }

    pub(crate) fn token_for(&self, window: isize, tab_index: usize) -> Option<TabToken> {
        self.raw_tabs
            .get(&window)
            .and_then(|tabs| tabs.items.get(tab_index))
            .map(|tab| tab.token.clone())
    }

    pub(crate) fn defer(&mut self, window: isize, tabs: ReadTabs) {
        self.deferred.retain(|(w, _)| *w != window);
        self.deferred.push((window, tabs));
    }

    pub(crate) fn take_deferred(&mut self) -> Vec<(isize, ReadTabs)> {
        std::mem::take(&mut self.deferred)
    }

    fn is_unread_supported(&self, window: isize) -> bool {
        self.supported.contains_key(&window) && !self.fetched.contains(&window)
    }

    fn cancel_batch(&mut self) {
        self.dwell_timer.stop();
        self.retry_timer.stop();
        self.busy_retries = 0;
        self.token.cancel();
        self.token = CancelToken::new();
        self.generation = self.generation.wrapping_add(1);
        self.active_app = None;
        self.queue.clear();
        self.in_flight = None;
    }
}

impl Drop for TabLoader {
    fn drop(&mut self) {
        self.cancel_all();
    }
}
