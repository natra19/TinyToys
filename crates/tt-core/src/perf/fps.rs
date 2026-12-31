//! The pure part of FPS: access to event tracing, frame statistics and the capture target.
//! Time is always passed in.

mod access;
mod frames;
mod target;

pub use access::{
    AccessChange, FpsAccess, FpsStep, Membership, added_by_app_after_read, added_by_app_before_add,
    may_capture,
};
pub use frames::{FpsReading, FrameStats};
pub use target::TargetRule;

use std::time::Duration;

/// Without a frame for this long there is no game.
const NO_GAME_AFTER: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests;
