//! The last 60 seconds of one series. Missed or slow samples and pauses leave a gap; nothing
//! is interpolated.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back graphs reach.
pub const SPAN: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Instant,
    /// `None` when the value could not be read.
    value: Option<f64>,
    /// Whether a line may connect it to the sample before.
    joined: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    /// How long before now.
    pub age: Duration,
    pub value: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub lowest: f64,
    pub average: f64,
    pub highest: f64,
    /// `None` when the latest sample has no value.
    pub current: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct History {
    interval: Duration,
    samples: VecDeque<Sample>,
    broken: bool,
}

impl History {
    pub fn new(interval: Duration) -> Self {
        Self {
            interval,
            samples: VecDeque::new(),
            broken: false,
        }
    }

    /// Samples already taken keep their gaps.
    pub fn set_interval(&mut self, interval: Duration) {
        self.interval = interval;
    }

    /// The next sample starts a new run, as after a pause.
    pub fn interrupt(&mut self) {
        self.broken = true;
    }

    /// A sample more than half an interval late starts a new run.
    pub fn push(&mut self, at: Instant, value: Option<f64>) {
        let last = self.samples.back().map(|sample| sample.at);
        if last.is_some_and(|last| at <= last) {
            return;
        }
        let limit = self.interval + self.interval / 2;
        let joined = !self.broken && last.is_some_and(|last| at - last <= limit);
        self.broken = false;
        self.samples.push_back(Sample { at, value, joined });
        while self
            .samples
            .front()
            .is_some_and(|sample| at - sample.at > SPAN)
        {
            self.samples.pop_front();
        }
    }

    /// The runs of connected points within the span, oldest first.
    pub fn runs(&self, now: Instant) -> Vec<Vec<Point>> {
        let mut runs: Vec<Vec<Point>> = Vec::new();
        let mut open = false;
        for sample in &self.samples {
            let age = now.saturating_duration_since(sample.at);
            let Some(value) = sample.value.filter(|_| age <= SPAN) else {
                open = false;
                continue;
            };
            let point = Point { age, value };
            match runs.last_mut() {
                Some(run) if open && sample.joined => run.push(point),
                _ => runs.push(vec![point]),
            }
            open = true;
        }
        runs
    }

    /// The sample nearest to `age`, if one is within half an interval of it.
    pub fn at_age(&self, now: Instant, age: Duration) -> Option<Point> {
        self.runs(now)
            .into_iter()
            .flatten()
            .min_by_key(|point| point.age.abs_diff(age))
            .filter(|point| point.age.abs_diff(age) <= self.interval / 2)
    }

    /// `None` when the span holds no value.
    pub fn stats(&self, now: Instant) -> Option<Stats> {
        let values: Vec<f64> = self
            .runs(now)
            .into_iter()
            .flatten()
            .map(|point| point.value)
            .collect();
        if values.is_empty() {
            return None;
        }
        Some(Stats {
            lowest: values.iter().copied().fold(f64::INFINITY, f64::min),
            average: values.iter().sum::<f64>() / values.len() as f64,
            highest: values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            current: self.samples.back().and_then(|sample| sample.value),
        })
    }
}

/// The top of a rate axis: `max` rounded up to 1, 2 or 5 times a power of ten, at least 1.
pub fn axis_max(max: f64) -> f64 {
    if !max.is_finite() || max <= 1.0 {
        return 1.0;
    }
    let power = 10f64.powf(max.log10().floor());
    [1.0, 2.0, 5.0]
        .into_iter()
        .map(|step| step * power)
        .find(|top| *top >= max)
        .unwrap_or(10.0 * power)
}

#[cfg(test)]
mod tests;
