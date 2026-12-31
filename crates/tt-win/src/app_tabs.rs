//! Read and switch tabs of supported desktop windows via Windows UI Automation.
//!
//! Queries run off the UI thread on short-lived worker threads with per-process
//! containment so a hung target window can never stall the app or other windows.
//! Tab titles are treated as private and are never logged, persisted, or shown in
//! `Debug` output.

use std::fmt;
use std::time::Duration;

mod logic;
mod uia;
mod worker;

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "test-support"))]
mod live_tests;

pub use worker::CancelToken;

/// Default wall-clock budget after which a caller that has moved on drops late results.
pub const LATE_LIMIT: Duration = Duration::from_millis(250);

/// Responsiveness check budget (`SendMessageTimeoutW` with `SMTO_ABORTIFHUNG`).
pub const HUNG_CHECK_MS: u32 = 50;

/// Maximum chrome-only depth searched for a `Tab` container.
pub const MAX_DEPTH: usize = 10;

/// Maximum UIA chrome nodes visited during a single breadth-first search before stopping.
pub const MAX_VISITED_NODES: usize = 256;

/// A single tab reported by [`read`] or [`read_async`].
///
/// The `Debug` implementation prints only lengths and flags, never `title`.
#[derive(Clone, PartialEq, Eq)]
pub struct Tab {
    /// Tab title exactly as reported by the target window.
    pub title: String,
    /// Whether this tab is currently active in the strip.
    pub active: bool,
    pub(crate) runtime_id: Vec<i32>,
    pub(crate) index: usize,
    pub(crate) strip_len: usize,
    pub(crate) title_unique: bool,
}

impl fmt::Debug for Tab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tab")
            .field("title_len", &self.title.len())
            .field("active", &self.active)
            .field("index", &self.index)
            .field("has_runtime_id", &(!self.runtime_id.is_empty()))
            .finish()
    }
}

/// The tabs of a window in strip order.
///
/// The `Debug` implementation prints only counts and flags, never tab titles.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Tabs {
    /// Non-empty tabs in strip order. Always empty when fewer than 2 tabs were found.
    pub items: Vec<Tab>,
    /// True when the strip is known to be cut short (no active tab appeared among `items`).
    pub truncated: bool,
}

impl Tabs {
    /// An empty tab list.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            items: Vec::new(),
            truncated: false,
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }
}

impl fmt::Debug for Tabs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tabs")
            .field("count", &self.items.len())
            .field("truncated", &self.truncated)
            .finish()
    }
}

/// Whether `process` (executable file name or full path, compared without case) is an
/// application whose windows may expose tabs.
///
/// Supported: `chrome`, `msedge`, `brave`, `firefox`, `WindowsTerminal`, and on
/// Windows 11 `Notepad` and Explorer folder windows (`CabinetWClass`). Use
/// [`supports_window`] when the window class name is also known.
#[must_use]
pub fn supports(process: &str) -> bool {
    logic::supports_for_os(process, None, uia::is_windows_11())
}

/// Like [`supports`], additionally requiring `CabinetWClass` for Explorer windows.
#[must_use]
pub fn supports_window(process: &str, class_name: &str) -> bool {
    logic::supports_for_os(process, Some(class_name), uia::is_windows_11())
}

/// Outcome of attempting to start an asynchronous tab read via [`read_async`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartRead {
    /// Background thread started and will deliver tabs via the callback unless cancelled.
    Started,
    /// Another query (or a waiting tab switch) for the same process or window is active;
    /// the caller may retry shortly.
    Busy,
    /// The read cannot run (the window is gone, inaccessible, or unsupported, the token is
    /// already cancelled, or a worker thread could not be spawned).
    NotPossible,
}

/// Reads the tabs of `window` on a background thread and passes them to `on_done`.
///
/// Windows belonging to the same process are read one at a time (for example, all
/// Chrome windows normally share one browser process), so a caller scanning several
/// windows of one process must request the next window after the previous one has
/// answered.
///
/// Returns [`StartRead::Busy`] if another query or waiting tab switch for the same
/// process is active, and [`StartRead::NotPossible`] if `token` is already cancelled or
/// `window` is unsupported, gone, or inaccessible. If `token` is cancelled before the
/// read completes, the walk stops and the result is dropped without calling `on_done`.
/// While `token` stays active, even a slow cold read is still delivered.
pub fn read_async(
    window: isize,
    token: CancelToken,
    on_done: impl FnOnce(Tabs) + Send + 'static,
) -> StartRead {
    if token.is_cancelled() {
        return StartRead::NotPossible;
    }
    let Some(target) = uia::window_target(window) else {
        return StartRead::NotPossible;
    };
    worker::global().run_read_async(
        target.pid,
        window,
        token,
        move |t| uia::read_window(window, t),
        on_done,
    )
}

/// Switches `window` to `tab` on a background thread and passes the outcome to `on_done`.
///
/// The caller is responsible for bringing `window` to the foreground and never waits on
/// this call. If another query for the same process is finishing (such as a cancelled tab
/// read), the worker thread waits on a condition variable up to `token`'s limit, ahead of
/// any reads. The token's limit covers both waiting and searching; if a newer select
/// arrives for the same process or window, the older one is cancelled so the last select
/// wins.
///
/// Returns `false` without starting a thread if `token` is already cancelled or `window`
/// is unsupported, gone, or inaccessible.
pub fn select_async(
    window: isize,
    tab: Tab,
    token: CancelToken,
    on_done: impl FnOnce(bool) + Send + 'static,
) -> bool {
    if token.is_cancelled() {
        return false;
    }
    let Some(target) = uia::window_target(window) else {
        return false;
    };
    worker::global().run_select_async(
        target.pid,
        window,
        token,
        move |t| uia::select_window(window, &tab, t),
        on_done,
    )
}

/// Blocking wrapper over [`read_async`] waiting at most `timeout`.
///
/// On timeout or unsupported/busy windows, returns [`Tabs::empty`] without waiting for
/// a stuck background thread.
#[must_use]
pub fn read(window: isize, timeout: Duration) -> Tabs {
    let Some(target) = uia::window_target(window) else {
        return Tabs::empty();
    };
    worker::global()
        .run_sync(target.pid, window, timeout, move |t| {
            uia::read_window(window, t)
        })
        .unwrap_or_else(Tabs::empty)
}

/// Blocking wrapper over [`select_async`] waiting at most `timeout`.
///
/// On timeout, uncertainty, or unsupported/busy windows, selects nothing and returns
/// `false` without waiting for a stuck background thread.
#[must_use]
pub fn select(window: isize, tab: &Tab, timeout: Duration) -> bool {
    let Some(target) = uia::window_target(window) else {
        return false;
    };
    let tab = tab.clone();
    worker::global()
        .run_select_sync(target.pid, window, timeout, move |t| {
            uia::select_window(window, &tab, t)
        })
        .unwrap_or(false)
}
