//! Waiting for the compositor, so that a window just closed is off the screen.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::Win32::Graphics::Dwm::DwmFlush;

/// Waits for two presents of the compositor, at most `limit`. `false` when they did not come in
/// time or could not be asked for.
///
/// `DwmFlush` has no time limit of its own, so it is called on a thread that may be left behind.
/// Its documentation promises only the caller's own surface updates, hence the second present.
pub fn flush(limit: Duration) -> bool {
    let (done, wait) = mpsc::sync_channel(1);
    let started = thread::Builder::new()
        .name("tt-dwm-flush".into())
        .spawn(move || {
            // SAFETY: no preconditions.
            let flushed = (0..2).all(|_| unsafe { DwmFlush() }.is_ok());
            // Nobody listens any more after the limit.
            let _ = done.send(flushed);
        });
    started.is_ok() && wait.recv_timeout(limit).unwrap_or(false)
}
