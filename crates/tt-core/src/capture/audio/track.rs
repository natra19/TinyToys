//! One source on the recording clock. Positions count frames of the mixed stream from its start.
//!
//! A packet goes where its time says: a gap becomes silence, what is late is cut off. A small
//! difference between where the samples are and where they belong (the device's clock running
//! unlike the recording's) is removed one sample at a time.

use std::collections::VecDeque;

use super::Frame;

/// A jump of at least this (20 ms) is a gap or an overlap, not drift.
const RESYNC: i64 = 960;
/// Differences up to this (1 ms) are left alone.
const DEADBAND: f64 = 48.0;
/// At most one sample in this many is added or dropped: 0.5 %.
const CORRECT_EVERY: u32 = 200;
/// Share of a new measurement in the smoothed difference.
const SMOOTHING: f64 = 1.0 / 16.0;

#[derive(Default)]
pub(super) struct Track {
    waiting: VecDeque<Frame>,
    /// Position of `waiting[0]`: what the mix has taken so far.
    taken: u64,
    /// Whether the next packet continues the one before.
    running: bool,
    /// Smoothed difference between where packets belong and where they are appended.
    error: f64,
    since_correction: u32,
}

impl Track {
    fn cursor(&self) -> u64 {
        self.taken + self.waiting.len() as u64
    }

    /// The next packet is placed by its time alone.
    pub(super) fn interrupted(&mut self) {
        self.running = false;
    }

    /// `at` is where the first frame belongs; `None` when the device does not know.
    pub(super) fn push(&mut self, at: Option<i64>, mut frames: &[Frame], broken: bool) {
        if let Some(at) = at {
            let difference = at - self.cursor() as i64;
            let jumped = broken && difference.unsigned_abs() as f64 > DEADBAND;
            if !self.running || jumped || difference.abs() > RESYNC {
                if difference > 0 {
                    let gap = difference as usize;
                    self.waiting.resize(self.waiting.len() + gap, [0.0, 0.0]);
                } else {
                    let late = (difference.unsigned_abs() as usize).min(frames.len());
                    frames = &frames[late..];
                }
                self.error = 0.0;
                self.running = true;
            } else {
                self.error += (difference as f64 - self.error) * SMOOTHING;
            }
        }
        self.append(frames);
    }

    fn append(&mut self, frames: &[Frame]) {
        for &frame in frames {
            self.since_correction = (self.since_correction + 1).min(CORRECT_EVERY);
            if self.since_correction == CORRECT_EVERY && self.error.abs() > DEADBAND {
                self.since_correction = 0;
                if self.error < 0.0 {
                    // Behind the samples: this one is left out.
                    self.error += 1.0;
                    continue;
                }
                let before = self.waiting.back().copied().unwrap_or(frame);
                self.waiting
                    .push_back([(before[0] + frame[0]) / 2.0, (before[1] + frame[1]) / 2.0]);
                self.error -= 1.0;
            }
            self.waiting.push_back(frame);
        }
    }

    /// Adds the next `into.len()` frames to the mix; where there are none, nothing.
    pub(super) fn mix(&mut self, into: &mut [Frame]) {
        let have = self.waiting.len().min(into.len());
        for (out, frame) in into.iter_mut().zip(self.waiting.drain(..have)) {
            out[0] += frame[0];
            out[1] += frame[1];
        }
        self.taken += into.len() as u64;
    }
}
