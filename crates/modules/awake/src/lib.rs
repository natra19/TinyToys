//! Awake: keeps the computer from sleeping when idle, for as long as the user says.
//!
//! The modes and their times are `tt_core::awake`, the power request is `tt_win::power`.

#[cfg_attr(test, allow(dead_code))]
mod live;
mod module;

pub use module::{AwakeModule, Shared, View};
