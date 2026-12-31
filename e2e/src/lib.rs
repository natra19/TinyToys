//! End-to-end harness: starts the built app, reads and drives it through UI Automation and
//! sends real input. Every scenario takes a [`Desk`] first. See `README.md`.

mod app;
mod desk;
mod hold;
mod session_end;
mod shots;
mod tray;
mod ui;

use std::thread;
use std::time::{Duration, Instant};

pub use app::{App, built_exe};
pub use desk::{Desk, evidence_dir};
pub use hold::{HeldHotkey, hold_hotkey};
pub use session_end::EndSession;
pub use tray::{open_tool_from_tray, tray_menu, tray_menu_named, wait_tray_icon};
pub use ui::{
    Element, Window, dialogs_of, explorer_windows, has_window, notices_of, tray_icons,
    window_report, windows_of, windows_titled,
};

/// Generous: a loaded machine must not make a scenario fail.
pub const TIMEOUT: Duration = Duration::from_secs(20);

const POLL: Duration = Duration::from_millis(50);

/// Polls until `probe` gives a value; panics with `what` when a look that began after
/// [`TIMEOUT`] still gives none: a single look held up by UI Automation is not the app's time.
#[track_caller]
pub fn wait_for<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        let late = start.elapsed() >= TIMEOUT;
        if let Some(value) = probe() {
            return value;
        }
        assert!(!late, "timed out waiting for {what}");
        thread::sleep(POLL);
    }
}

#[track_caller]
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    wait_for(what, || done().then_some(()));
}
