//! Decisions of a screen recording: sizes, timing, stop rules, queueing, file recovery and the
//! colour of the video. The Windows layer only carries them out.

pub mod clicks;
pub mod colour;
pub mod fragments;
pub mod grid;
pub mod plan;
pub mod queue;
pub mod recovery;
pub mod seekable;
pub mod stop;
pub mod timeline;

#[cfg(test)]
mod tests;
