//! A constant frame rate for encoders that give every picture the length of one frame: which
//! samples to write, and how many to leave out when the encoder is too slow.
//!
//! Everything is counted in slots of one frame. The file sink stores lengths only, and for the
//! last sample of a fragment the encoder's length of one slot: a longer sample there loses the
//! rest. What the file really holds is reported back with [`Grid::stored`] and repaid with
//! further samples, so the time line stays right.

use std::collections::VecDeque;
use std::time::Duration;

/// Fewest samples a second the grid goes down to.
const SLOWEST: u32 = 6;

#[derive(Debug)]
pub struct Grid {
    rate: u32,
    /// Slots one sample covers; more than one while the encoder is behind.
    stride: u32,
    /// Slots the file holds, as far as known.
    file: u64,
    /// Slots handed to the encoder: the time of the next sample. Never goes back.
    given: u64,
    /// Where the file should be by now.
    target: u64,
    /// Lengths handed over and not yet seen in the file.
    pending: VecDeque<u32>,
    /// Samples handed over.
    samples: u64,
    /// When the stride was last looked at, and the samples the encoder had done then.
    looked: u64,
    done: u64,
    last: u32,
}

impl Grid {
    pub fn new(rate: u32) -> Self {
        Self {
            rate: rate.max(1),
            stride: 1,
            file: 0,
            given: 0,
            target: 0,
            pending: VecDeque::new(),
            samples: 0,
            looked: 0,
            done: 0,
            last: 1,
        }
    }

    /// The samples (start and length in slots) that bring the file towards `until`. Only whole
    /// strides are written: what is left over goes to the next picture, so that pictures are
    /// left out evenly while the encoder is behind.
    pub fn fill(&mut self, until: Duration) -> Vec<(u64, u32)> {
        let slot = (until.as_nanos() * u128::from(self.rate) + 500_000_000) / 1_000_000_000;
        self.target = u64::try_from(slot).unwrap_or(u64::MAX);
        let mut samples = Vec::new();
        while self.target.saturating_sub(self.file) >= u64::from(self.stride) {
            samples.push(self.add(self.stride));
        }
        samples
    }

    /// The samples that end the video: what is left over, and a last one of one slot, so that
    /// the file does not end on a length that is not stored.
    pub fn closing(&mut self) -> Vec<(u64, u32)> {
        let left = u32::try_from(self.target.saturating_sub(self.file)).unwrap_or(u32::MAX);
        let mut samples = Vec::new();
        if left > 1 {
            samples.push(self.add(left - 1));
        }
        if left > 0 || self.last > 1 {
            samples.push(self.add(1));
        }
        samples
    }

    fn add(&mut self, length: u32) -> (u64, u32) {
        let sample = (self.given, length);
        self.samples += 1;
        self.given += u64::from(length);
        self.file += u64::from(length);
        self.pending.push_back(length);
        self.last = length;
        sample
    }

    /// The next `count` samples are in the file and take `slots` there.
    pub fn stored(&mut self, count: usize, slots: u64) {
        let count = count.min(self.pending.len());
        let meant: u64 = self.pending.drain(..count).map(u64::from).sum();
        self.file = self.file.saturating_sub(meant.saturating_sub(slots));
    }

    /// Once a second of video: while the encoder is more than `high` samples behind, the
    /// stride is set by the speed it showed, so that it catches up; with time to spare it goes
    /// back one step.
    pub fn adapt(&mut self, backlog: u64, high: u64) {
        let span = self.given - self.looked;
        if span < u64::from(self.rate) {
            return;
        }
        let done = self.samples.saturating_sub(backlog);
        if backlog > high {
            // Behind, so it has been working all along: this is what it can do.
            let a_second = done.saturating_sub(self.done) * u64::from(self.rate) / span;
            let needed = u64::from(self.rate) / a_second.max(1) + 1;
            // A longer sample holds few to a fragment, and each fragment loses one stride.
            let most = (self.rate / SLOWEST).max(1);
            let needed = u32::try_from(needed).unwrap_or(most).min(most);
            self.stride = self.stride.max(needed);
        } else if backlog < high / 4 && self.stride > 1 {
            self.stride -= 1;
        }
        self.looked = self.given;
        self.done = done;
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }
}
