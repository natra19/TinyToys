//! The sound of a recording: what each device delivers is converted to 48 kHz stereo, placed on
//! the recording clock and mixed into one continuous stream of 16-bit samples.
//!
//! Every time given in is a reading of one clock; nothing here reads it.

pub mod format;
pub mod resample;
pub mod stream;
mod track;

#[cfg(test)]
mod tests;

pub use format::{Format, SampleKind};
pub use stream::{Packet, SoundStream, Source};

/// Frames a second of the mixed stream.
pub const RATE: u32 = 48_000;

/// One stereo frame, left and right, full scale at 1.0.
pub type Frame = [f32; 2];
