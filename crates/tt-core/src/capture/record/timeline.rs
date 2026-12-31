//! Media time: the capture clock with the pauses taken out, and the pacing of frames.

use std::time::Duration;

/// A still screen is written again after this time.
pub const STILL_REPEAT: Duration = Duration::from_millis(500);
/// A key frame at least this often.
pub const KEY_INTERVAL: Duration = Duration::from_secs(1);

/// All times given in are readings of one clock; all results are media time.
#[derive(Clone, Debug)]
pub struct Timeline {
    start: Duration,
    /// Finished pauses, in order.
    pauses: Vec<(Duration, Duration)>,
    paused_at: Option<Duration>,
}

impl Timeline {
    pub fn new(start: Duration) -> Self {
        Self {
            start,
            pauses: Vec::new(),
            paused_at: None,
        }
    }

    pub fn is_paused(&self) -> bool {
        self.paused_at.is_some()
    }

    pub fn pause(&mut self, now: Duration) {
        self.paused_at.get_or_insert(now.max(self.start));
    }

    pub fn resume(&mut self, now: Duration) {
        if let Some(from) = self.paused_at.take() {
            self.pauses.push((from, now.max(from)));
        }
    }

    /// The media time of something captured at `at`; `None` before the start or in a pause.
    pub fn stamp(&self, at: Duration) -> Option<Duration> {
        if at < self.start || self.paused_at.is_some_and(|from| at >= from) {
            return None;
        }
        let mut paused = Duration::ZERO;
        for &(from, to) in &self.pauses {
            if at < from {
                break;
            }
            if at < to {
                return None;
            }
            paused += to - from;
        }
        Some(at - self.start - paused)
    }

    /// Length of the recording up to `now`.
    pub fn elapsed(&self, now: Duration) -> Duration {
        let end = self.paused_at.unwrap_or(now).max(self.start);
        let paused: Duration = self.pauses.iter().map(|&(from, to)| to - from).sum();
        (end - self.start).saturating_sub(paused)
    }

    /// The part of a sound block of `frames` samples per channel, the first captured at `at`,
    /// that is recorded: samples to skip, samples to take and the media time of the first one
    /// taken. A block cut by a pause or the start keeps its first recorded run.
    pub fn clip(&self, at: Duration, frames: usize, rate: u32) -> Option<(usize, usize, Duration)> {
        let time = |i: usize| at + Duration::from_nanos(i as u64 * 1_000_000_000 / u64::from(rate));
        let skip = (0..frames).find(|&i| self.stamp(time(i)).is_some())?;
        let take = (skip..frames)
            .take_while(|&i| self.stamp(time(i)).is_some())
            .count();
        Some((skip, take, self.stamp(time(skip))?))
    }
}

/// What to do at a moment of the recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emit {
    Nothing,
    /// Write the newest picture.
    Fresh,
    /// Nothing changed for a while: write the last picture again.
    Repeat,
}

/// Keeps the frame rate under its ceiling. Times are media time.
#[derive(Clone, Debug)]
pub struct Pacer {
    interval: Duration,
    next: Duration,
    last: Option<Duration>,
}

impl Pacer {
    pub fn new(frame_rate: u32) -> Self {
        Self {
            interval: Duration::from_secs(1) / frame_rate.max(1),
            next: Duration::ZERO,
            last: None,
        }
    }

    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// When a waiting picture may be written.
    pub fn due(&self) -> Duration {
        self.next.saturating_sub(self.slack())
    }

    pub fn decide(&self, now: Duration, waiting: bool) -> Emit {
        if waiting && now >= self.due() {
            Emit::Fresh
        } else if self.last.is_some_and(|last| now >= last + STILL_REPEAT) {
            Emit::Repeat
        } else {
            Emit::Nothing
        }
    }

    /// Takes note of a picture written for `time` and returns the time it gets, which is
    /// after the one before.
    pub fn wrote(&mut self, time: Duration) -> Duration {
        let time = match self.last {
            Some(last) => time.max(last + Duration::from_millis(1)),
            None => time,
        };
        self.next = (self.next + self.interval).max(time + self.interval - self.slack());
        self.last = Some(time);
        time
    }

    /// Lets the next picture through at once, after a pause.
    pub fn restart(&mut self) {
        self.next = Duration::ZERO;
    }

    /// Capture times jitter around the screen's refresh.
    fn slack(&self) -> Duration {
        self.interval / 8
    }
}
