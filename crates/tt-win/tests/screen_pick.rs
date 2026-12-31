//! Screen picking on the real desktop.
//!
//! `cargo test -p tt-win --features test-support --test screen_pick -- --ignored --test-threads=1`

#![cfg(feature = "test-support")]

#[path = "screen_pick/input.rs"]
mod input;
#[path = "screen_pick/monitors.rs"]
mod monitors;
#[path = "screen_pick/release.rs"]
mod release;
#[path = "screen_pick/support.rs"]
mod support;
tt_win::helper_process_test!();
