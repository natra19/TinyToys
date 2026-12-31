//! Spec point S3 and pictures of every state, on the real desktop.
//!
//! `cargo test -p advanced-copy --test popup_desktop -- --ignored --test-threads=1`
//! Pictures go to `TT_POPUP_SHOTS`, or nowhere when it is not set.

#[allow(dead_code)]
#[path = "../src/popup.rs"]
mod popup;

#[allow(dead_code)]
#[path = "popup_desktop/demo.rs"]
mod demo;
#[path = "popup_desktop/s3.rs"]
mod s3;
#[path = "popup_desktop/shots.rs"]
mod shots;
#[path = "popup_desktop/ui_thread.rs"]
mod ui_thread;

tt_win::helper_process_test!();
