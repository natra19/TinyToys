//! Note windows on the real desktop: typing, drag, resize, focus and Esc, and pictures.
//!
//! `cargo test -p desk-notes --test ui_desktop -- --ignored --test-threads=1`
//! Pictures go to `TT_NOTES_SHOTS`, or nowhere when it is not set.

#[path = "ui_desktop/behaviour.rs"]
mod behaviour;
#[path = "ui_desktop/harness.rs"]
mod harness;
#[path = "ui_desktop/shots.rs"]
mod shots;

tt_win::helper_process_test!();
