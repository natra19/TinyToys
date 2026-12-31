//! The pure part of the System info tab: what is shown, what is copied, the load state and the
//! loader thread's loop. The types and the source trait are in [`tt_core::perf::system`].

pub mod names;
pub mod overview;
pub mod report;
pub mod state;
pub mod view;

pub(crate) mod loader;
pub(crate) mod source;

#[cfg(test)]
pub(crate) mod samples;
