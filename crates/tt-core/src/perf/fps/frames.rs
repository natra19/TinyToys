//! FPS, frame time and 1% low from frame times.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use super::NO_GAME_AFTER;

const RATE_WINDOW: Duration = Duration::from_secs(1);
const LOW_WINDOW: Duration = Duration::from_secs(30);
/// Fewer frames than this say nothing about the slowest hundredth.
const LOW_MIN_FRAMES: usize = 100;

/// What is shown; `None` is "not available", never zero.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FpsReading {
    pub fps: Option<f64>,
    pub frame_ms: Option<f64>,
    /// Longest valid frame interval in the last second, for Traces stall markers.
    pub max_frame_ms: Option<f64>,
    pub low1: Option<f64>,
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    at: Instant,
    ms: f64,
}

/// The frames of the last 30 s, oldest first.
#[derive(Debug, Default)]
pub struct FrameStats {
    frames: VecDeque<Frame>,
}

impl FrameStats {
    /// `frame_ms` is the time since the previous present; `at` must not go backwards.
    /// A value that is no duration is ignored.
    pub fn push(&mut self, frame_ms: f64, at: Instant) {
        if !(frame_ms.is_finite() && frame_ms > 0.0) {
            return;
        }
        self.expire(at);
        self.frames.push_back(Frame { at, ms: frame_ms });
    }

    /// Forgets everything, as for another target.
    pub fn clear(&mut self) {
        self.frames.clear();
    }

    pub fn reading(&mut self, now: Instant) -> FpsReading {
        self.expire(now);
        let playing = self
            .frames
            .back()
            .is_some_and(|frame| now.saturating_duration_since(frame.at) < NO_GAME_AFTER);
        if !playing {
            return FpsReading::default();
        }
        let (count, total, longest) = self
            .frames
            .iter()
            .rev()
            .take_while(|frame| now.saturating_duration_since(frame.at) < RATE_WINDOW)
            .fold((0u32, 0.0, 0.0_f64), |(count, total, longest), frame| {
                (count + 1, total + frame.ms, longest.max(frame.ms))
            });
        FpsReading {
            fps: (count > 0).then(|| f64::from(count)),
            frame_ms: (count > 0).then(|| total / f64::from(count)),
            max_frame_ms: (count > 0).then_some(longest),
            low1: self.low1(),
        }
    }

    /// 1000 / the 99th percentile (nearest rank) of the frame times.
    fn low1(&self) -> Option<f64> {
        if self.frames.len() < LOW_MIN_FRAMES {
            return None;
        }
        let mut times: Vec<f64> = self.frames.iter().map(|frame| frame.ms).collect();
        let index = (times.len() * 99).div_ceil(100) - 1;
        let (_, slow, _) = times.select_nth_unstable_by(index, f64::total_cmp);
        Some(1000.0 / *slow)
    }

    fn expire(&mut self, now: Instant) {
        while self
            .frames
            .front()
            .is_some_and(|frame| now.saturating_duration_since(frame.at) >= LOW_WINDOW)
        {
            self.frames.pop_front();
        }
    }
}
