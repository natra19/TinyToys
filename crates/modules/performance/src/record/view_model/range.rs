//! The time range in view: presets, zoom and pan. It never ends after now.

const MINUTE_MS: i64 = 60_000;
const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

pub(crate) const MIN_LEN_MS: i64 = 10 * MINUTE_MS;
pub(crate) const MAX_LEN_MS: i64 = 30 * DAY_MS;
/// 1 h, 6 h, 24 h, 7 d, 30 d; the first is the default.
pub(crate) const PRESETS_MS: [i64; 5] = [HOUR_MS, 6 * HOUR_MS, DAY_MS, 7 * DAY_MS, MAX_LEN_MS];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TimeRange {
    pub(crate) start_ms: i64,
    pub(crate) end_ms: i64,
}

impl TimeRange {
    pub(crate) fn ending(end_ms: i64, length_ms: i64) -> Self {
        let length = length_ms.clamp(MIN_LEN_MS, MAX_LEN_MS);
        Self {
            start_ms: end_ms - length,
            end_ms,
        }
    }

    pub(crate) fn len_ms(self) -> i64 {
        self.end_ms - self.start_ms
    }

    /// The time at a fraction of the width, 0 at the left edge.
    pub(crate) fn time_at(self, fraction: f64) -> i64 {
        self.start_ms + (self.len_ms() as f64 * fraction.clamp(0.0, 1.0)).round() as i64
    }

    /// `factor` below 1 zooms in. The time under `anchor`, a fraction of the width, stays
    /// there unless that would end the range after now.
    pub(crate) fn zoom(self, factor: f64, anchor: f64, now_ms: i64) -> Self {
        let length = ((self.len_ms() as f64 * factor).round() as i64).clamp(MIN_LEN_MS, MAX_LEN_MS);
        let anchor = anchor.clamp(0.0, 1.0);
        let end = self.time_at(anchor) + (length as f64 * (1.0 - anchor)).round() as i64;
        Self::ending(end.min(now_ms), length)
    }

    /// Moves by `delta_ms`, no further than the oldest record at the left edge or now at the
    /// right one.
    pub(crate) fn pan(self, delta_ms: i64, oldest_ms: i64, now_ms: i64) -> Self {
        let length = self.len_ms();
        let first_end = (oldest_ms + length).min(now_ms);
        // A range already left of the oldest record, after zooming out, is not pushed right.
        let lowest = first_end.min(self.end_ms);
        Self::ending((self.end_ms + delta_ms).clamp(lowest, now_ms), length)
    }

    /// Starts at the oldest record.
    pub(crate) fn home(self, oldest_ms: i64, now_ms: i64) -> Self {
        Self::ending((oldest_ms + self.len_ms()).min(now_ms), self.len_ms())
    }

    /// Ends now.
    pub(crate) fn latest(self, now_ms: i64) -> Self {
        Self::ending(now_ms, self.len_ms())
    }

    /// Unchanged when `time_ms` is in view, else centred on it.
    pub(crate) fn showing(self, time_ms: i64, now_ms: i64) -> Self {
        if (self.start_ms..=self.end_ms).contains(&time_ms) {
            return self;
        }
        Self::ending((time_ms + self.len_ms() / 2).min(now_ms), self.len_ms())
    }
}
