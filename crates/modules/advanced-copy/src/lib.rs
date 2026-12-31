//! Advanced Copy: paste in the format you need, collect what you copy.
//!
//! `engine` is the state machine of the paste and copy runs, `module` connects it to the app,
//! `popup` is the paste menu's UI.

mod engine;
mod module;
mod popup;
mod popup_events;

pub use module::{AdvancedCopy, Handle};

#[cfg(test)]
tt_win::helper_process_test!();
