//! Per-metric 1 Hz ring buffer for the Traces layout, retained only while shown.
//!
//! No timers, no polling, no interpolation across missing seconds. At most [`MAX_SAMPLES`]
//! (60) slots per plotted series are kept in memory and all stale history is discarded on hide.

use std::collections::{BTreeMap, VecDeque};

use super::metrics::{Metric, SampleValue, State};

/// Maximum samples retained per metric (one per second for 60 seconds).
pub const MAX_SAMPLES: usize = 60;

/// One 1-second slot in a metric's history.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SamplePoint {
    /// Gap or uncollected second: left blank, never interpolated.
    Missing,
    Scalar {
        value: f32,
        slow: bool,
    },
    Dual {
        primary: f32,
        secondary: f32,
    },
}

#[derive(Clone, Debug)]
struct Series {
    points: VecDeque<SamplePoint>,
    ceiling: f32,
}

impl Series {
    fn new(metric: Metric) -> Self {
        Self {
            points: VecDeque::with_capacity(MAX_SAMPLES),
            ceiling: metric.default_ceiling(),
        }
    }

    fn push(&mut self, point: SamplePoint, ceiling: Option<f32>) {
        if let Some(ceiling) = ceiling
            && ceiling.is_finite()
            && ceiling > 0.0
        {
            self.ceiling = ceiling;
        }
        if self.points.len() == MAX_SAMPLES {
            self.points.pop_front();
        }
        self.points.push_back(point);
    }
}

/// Bounded in-memory history for every overlay metric.
#[derive(Clone, Debug, Default)]
pub struct History {
    series: BTreeMap<Metric, Series>,
}

impl History {
    /// Appends one second's readings. Missing readings push an explicit gap.
    pub fn push(&mut self, states: &[(Metric, State)]) {
        for (metric, state) in states {
            let (point, ceiling) = match state {
                State::Value(value) => match value.plot {
                    Some(SampleValue::Scalar {
                        value,
                        ceiling,
                        slow,
                    }) => (SamplePoint::Scalar { value, slow }, Some(ceiling)),
                    Some(SampleValue::Dual {
                        primary,
                        secondary,
                        ceiling,
                    }) => (SamplePoint::Dual { primary, secondary }, Some(ceiling)),
                    None => (SamplePoint::Missing, None),
                },
                State::Missing(_) => (SamplePoint::Missing, None),
                State::Unavailable(_) => continue,
            };
            self.series
                .entry(*metric)
                .or_insert_with(|| Series::new(*metric))
                .push(point, ceiling);
        }
    }

    /// Drops all history (called when the overlay hides).
    pub fn clear(&mut self) {
        self.series.clear();
    }

    /// Drops FPS-family series (called when the captured game changes).
    pub fn clear_fps(&mut self) {
        for metric in [Metric::Fps, Metric::FrameTime, Metric::Low1] {
            self.series.remove(&metric);
        }
    }

    /// Returns exactly `seconds` slots (right-aligned, uncollected left time as
    /// [`SamplePoint::Missing`]) and the stable ceiling for `metric`.
    pub fn window(&self, metric: Metric, seconds: u8) -> (Vec<SamplePoint>, f32) {
        let count = usize::from(seconds).clamp(1, MAX_SAMPLES);
        let Some(series) = self.series.get(&metric) else {
            return (vec![SamplePoint::Missing; count], metric.default_ceiling());
        };
        let available = series.points.len();
        let mut out = Vec::with_capacity(count);
        if available < count {
            out.resize(count - available, SamplePoint::Missing);
            out.extend(series.points.iter().copied());
        } else {
            let skip = available - count;
            out.extend(series.points.iter().skip(skip).copied());
        }
        (out, series.ceiling)
    }

    /// Deterministic 60-second synthetic series for the settings preview and render tests.
    /// Includes a brief gap in CPU and two slow-frame spikes (>33.3 ms) in FrameTime.
    pub fn synthetic() -> Self {
        let mut history = Self::default();
        for tick in 0..MAX_SAMPLES {
            let t = tick as f32;
            let wave = |phase: f32, freq: f32| (t * freq + phase).sin();
            let mut push = |metric: Metric, point: SamplePoint, ceiling: f32| {
                history
                    .series
                    .entry(metric)
                    .or_insert_with(|| Series::new(metric))
                    .push(point, Some(ceiling));
            };
            push(
                Metric::Fps,
                SamplePoint::Scalar {
                    value: (136.0 + 18.0 * wave(0.2, 0.35) + 9.0 * wave(1.1, 0.9))
                        .clamp(60.0, 220.0),
                    slow: false,
                },
                240.0,
            );
            let slow_frame = tick == 42 || tick == 53;
            let frame_val = if slow_frame {
                41.0 + (tick % 3) as f32
            } else {
                7.2 + 2.4 * wave(0.5, 0.4).abs()
            };
            push(
                Metric::FrameTime,
                SamplePoint::Scalar {
                    value: frame_val,
                    slow: slow_frame,
                },
                50.0,
            );
            push(
                Metric::Low1,
                SamplePoint::Scalar {
                    value: (96.0 + 14.0 * wave(0.7, 0.3)).clamp(40.0, 180.0),
                    slow: false,
                },
                240.0,
            );
            // Brief gap in CPU so the preview illustrates non-interpolated gaps.
            let cpu_point = if (43..=45).contains(&tick) {
                SamplePoint::Missing
            } else {
                SamplePoint::Scalar {
                    value: (38.0 + 14.0 * wave(0.1, 0.28) + 6.0 * wave(2.0, 0.7)).clamp(12.0, 88.0),
                    slow: false,
                }
            };
            push(Metric::Cpu, cpu_point, 100.0);
            push(
                Metric::Gpu,
                SamplePoint::Scalar {
                    value: (64.0 + 18.0 * wave(1.4, 0.25) + 7.0 * wave(0.3, 0.8)).clamp(20.0, 96.0),
                    slow: false,
                },
                100.0,
            );
            push(
                Metric::CpuTemp,
                SamplePoint::Scalar {
                    value: (58.0 + 4.0 * wave(0.4, 0.15)).clamp(45.0, 85.0),
                    slow: false,
                },
                120.0,
            );
            push(
                Metric::GpuTemp,
                SamplePoint::Scalar {
                    value: (67.0 + 3.0 * wave(1.2, 0.18)).clamp(50.0, 85.0),
                    slow: false,
                },
                120.0,
            );
            push(
                Metric::CpuPower,
                SamplePoint::Scalar {
                    value: (42.0 + 12.0 * wave(0.3, 0.3)).clamp(15.0, 120.0),
                    slow: false,
                },
                250.0,
            );
            push(
                Metric::GpuPower,
                SamplePoint::Scalar {
                    value: (155.0 + 35.0 * wave(0.9, 0.26)).clamp(40.0, 320.0),
                    slow: false,
                },
                600.0,
            );
            let gib = 1024.0 * 1024.0 * 1024.0;
            push(
                Metric::Ram,
                SamplePoint::Scalar {
                    value: (9.2 + 0.4 * wave(0.0, 0.12)) * gib,
                    slow: false,
                },
                16.0 * gib,
            );
            push(
                Metric::Vram,
                SamplePoint::Scalar {
                    value: (3.1 + 0.3 * wave(1.5, 0.14)) * gib,
                    slow: false,
                },
                8.0 * gib,
            );
            push(
                Metric::Net,
                SamplePoint::Dual {
                    primary: (220.0 + 140.0 * wave(0.4, 0.32).abs()).clamp(10.0, 600.0),
                    secondary: (70.0 + 50.0 * wave(1.7, 0.45).abs()).clamp(5.0, 220.0),
                },
                1000.0,
            );
            push(
                Metric::Fan,
                SamplePoint::Scalar {
                    value: (2400.0 + 300.0 * wave(0.6, 0.2)).clamp(1200.0, 4200.0),
                    slow: false,
                },
                6000.0,
            );
            push(
                Metric::Battery,
                SamplePoint::Scalar {
                    value: (78.0 - 0.04 * t).clamp(50.0, 100.0),
                    slow: false,
                },
                100.0,
            );
        }
        history
    }
}

#[cfg(test)]
mod tests;
