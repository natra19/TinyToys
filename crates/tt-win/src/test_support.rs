//! Helpers for tests that drive the real desktop (feature `test-support`).
//!
//! Every such test is `#[ignore]`d, holds a [`DesktopSession`] and saves the
//! clipboard with a [`ClipboardGuard`]. A test binary that opens helper windows
//! declares them with [`crate::helper_process_test!`].

mod backstop;
mod capture;
mod child;
mod clipboard_guard;
mod fake_window;
mod helper;
mod hidden_desktop;
mod input;
mod keys;
mod pattern_window;
mod power_state;
mod probe_window;
mod resources;
mod session;
mod tray_window;
mod window;
mod write;

use std::io::Write;
use std::thread;
use std::time::{Duration, Instant};

pub use capture::{screen_row, screenshot};
pub use child::ChildProcess;
pub use clipboard_guard::ClipboardGuard;
pub use fake_window::FakeWindow;
pub use helper::{OwnWindow, serve_if_helper};
pub use hidden_desktop::{desktop_name, on_hidden_desktop};
pub use input::{HeldButton, chord, click, hold_button, move_mouse, type_text};
pub use keys::HeldKeys;
pub use pattern_window::PatternWindow;
pub use power_state::{ExecutionState, execution_state};
pub use probe_window::{
    ProbeWindow, WindowStyles, active_window, layered_alpha, min_track_size, send_dpi_change,
    window_at, window_dpi, window_exists, window_styles, window_titled, write_bare_styles,
};
pub use resources::{own_gui_resources, own_handle_count};
pub(crate) use session::key_state_hidden;
pub use session::{DesktopSession, SessionError, swallow_next_key_up, swallow_next_key_up_unseen};
pub use tray_window::{TRAY_WINDOW_CLASS, ask_tray_menu};
pub use window::{
    ClipboardHolder, DelayedSource, EditKind, TestWindow, WindowOptions, find_window, window_title,
};

pub use write::{write_clipboard, write_history};

/// How often `send_chord` had to release modifiers a second time.
pub fn recovered_releases() -> usize {
    crate::input::RECOVERED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Declares the test through which this binary serves as its own helper process.
#[macro_export]
macro_rules! helper_process_test {
    () => {
        #[test]
        #[ignore = "entry point of helper processes"]
        fn tt_helper_process() {
            $crate::test_support::serve_if_helper();
        }
    };
}

/// Prints a skip reason past the test harness' output capture. A skip is not a pass.
pub fn skip(reason: &str) {
    let _ = writeln!(std::io::stderr(), "SKIPPED (not verified): {reason}");
}

/// Dispatches this thread's messages until `done` or the timeout. True if done.
pub fn pump_until(timeout: Duration, mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        helper::dispatch_pending();
        if done() {
            return true;
        }
        if start.elapsed() >= timeout {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
}
