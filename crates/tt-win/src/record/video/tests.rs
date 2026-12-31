//! Headless tests: generated frames, short files in a temporary folder, read back with Media
//! Foundation's source reader.

mod convert;
mod endings;
mod files;
mod keyframes;
mod measure;
mod mouse;
mod muxer;
pub(crate) mod pipeline;
mod quiet;
pub(crate) mod read;
pub(crate) mod screen;
mod seekable;
mod slow;
pub(crate) mod writer;

/// Ends the whole test process when a test is not done in time: a call into Media Foundation
/// that hangs cannot be left any other way. Keep the guard until the test is over.
#[must_use]
pub(crate) fn time_limit(seconds: u64) -> std::sync::mpsc::Sender<()> {
    let (guard, dropped) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let limit = std::time::Duration::from_secs(seconds);
        if dropped.recv_timeout(limit) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprintln!("a recording test ran longer than {seconds} s");
            std::process::abort();
        }
    });
    guard
}
