//! The frames of the running capture, filled on the capture's thread.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tt_core::perf::fps::{FpsReading, FrameStats};
use tt_win::fps_capture::{CaptureError, Frame};

/// A swap chain without a frame for this long is forgotten.
const CHAIN_KEPT: Duration = Duration::from_secs(30);

struct Chain {
    stats: FrameStats,
    latest: Instant,
}

#[derive(Default)]
pub(super) struct Meter {
    /// Which capture may write.
    pub(super) generation: u64,
    /// A process can have several swap chains, each with its own frame times.
    chains: HashMap<u64, Chain>,
    /// Where the capture's own time starts. Frames are placed by that time, not by when
    /// they come in: PresentMon writes its rows in bursts.
    origin: Option<Instant>,
    latest: Option<Instant>,
    /// A frame came in since [`Self::take_new`].
    new: bool,
    pub(super) failure: Option<CaptureError>,
}

pub(super) fn lock(meter: &Mutex<Meter>) -> MutexGuard<'_, Meter> {
    meter.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Meter {
    /// Forgets everything; returns the number of the next capture.
    pub(super) fn reset(&mut self) -> u64 {
        *self = Self {
            generation: self.generation + 1,
            ..Self::default()
        };
        self.generation
    }

    pub(super) fn frame(&mut self, frame: Frame) {
        let at = *self.origin.get_or_insert_with(Instant::now) + frame.at;
        self.new = true;
        let latest = self.latest.map_or(at, |latest| latest.max(at));
        self.latest = Some(latest);
        let chain = self
            .chains
            .entry(frame.swap_chain)
            .or_insert_with(|| Chain {
                stats: FrameStats::default(),
                latest: at,
            });
        chain.latest = chain.latest.max(at);
        chain.stats.push(frame.interval_ms, chain.latest);
        self.chains
            .retain(|_, chain| latest.saturating_duration_since(chain.latest) < CHAIN_KEPT);
    }

    pub(super) fn take_new(&mut self) -> bool {
        std::mem::take(&mut self.new)
    }

    /// Of the swap chain with the most presents in the second up to the newest frame.
    pub(super) fn reading(&mut self) -> FpsReading {
        let Some(latest) = self.latest else {
            return FpsReading::default();
        };
        self.chains
            .values_mut()
            .map(|chain| chain.stats.reading(latest))
            .max_by(|a, b| a.fps.unwrap_or(0.0).total_cmp(&b.fps.unwrap_or(0.0)))
            .unwrap_or_default()
    }
}
