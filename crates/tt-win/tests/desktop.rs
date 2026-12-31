//! Spec points S1, S2, S4, S5 and S7 on the real desktop.
//!
//! `cargo test -p tt-win --all-features --test desktop -- --ignored --test-threads=1`

#![cfg(feature = "test-support")]

#[path = "desktop/common.rs"]
mod common;
#[path = "desktop/s1_hotkeys.rs"]
mod s1_hotkeys;
#[path = "desktop/s2_browser.rs"]
mod s2_browser;
#[path = "desktop/s2_paste.rs"]
mod s2_paste;
#[path = "desktop/s4_sequence.rs"]
mod s4_sequence;
#[path = "desktop/s5_roundtrip.rs"]
mod s5_roundtrip;
#[path = "desktop/s7_history.rs"]
mod s7_history;
#[path = "desktop/support.rs"]
mod support;

tt_win::helper_process_test!();
