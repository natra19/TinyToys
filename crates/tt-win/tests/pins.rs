//! Always On Top on the real desktop.
//!
//! `cargo test -p tt-win --all-features --test pins -- --ignored --test-threads=1`

#![cfg(feature = "test-support")]

#[path = "pins/cleanup.rs"]
mod cleanup;
#[path = "pins/follow.rs"]
mod follow;
#[path = "pins/review.rs"]
mod review;
#[path = "pins/support.rs"]
mod support;

tt_win::helper_process_test!();
