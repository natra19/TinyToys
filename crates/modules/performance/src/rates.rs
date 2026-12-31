//! Rates of the processes from two snapshots, matched by identity.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tt_core::perf::{
    GpuEngines, ProcessIdentity, ProcessList, ProcessRecord, Reading, Unavailable,
};

/// 100 ns ticks per second.
const TICKS_PER_SECOND: f64 = 10_000_000.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProcessRates {
    /// Share of all logical processors, 0 to 100.
    pub cpu_percent: Reading<f32>,
    /// Read plus written.
    pub io_bytes_per_s: Reading<f64>,
    /// Busiest engine type, 0 to 100.
    pub gpu_percent: Reading<f32>,
}

/// The snapshot before the current one.
#[derive(Clone, Copy, Debug)]
pub struct Previous<'a> {
    pub processes: &'a [ProcessRecord],
    pub at: Instant,
}

/// The rates of every process of `current`, taken at `at`.
pub fn process_rates(
    previous: Option<Previous<'_>>,
    current: &ProcessList,
    at: Instant,
) -> HashMap<ProcessIdentity, ProcessRates> {
    let elapsed = previous
        .and_then(|previous| at.checked_duration_since(previous.at))
        .filter(|elapsed| !elapsed.is_zero());
    let earlier: HashMap<ProcessIdentity, &ProcessRecord> = previous
        .map(|previous| previous.processes)
        .unwrap_or_default()
        .iter()
        .map(|record| (record.identity, record))
        .collect();
    current
        .processes
        .iter()
        .map(|record| {
            let pair = earlier.get(&record.identity).copied().zip(elapsed);
            let rates = ProcessRates {
                cpu_percent: cpu_percent(record, pair, current.logical_processors),
                io_bytes_per_s: io_rate(record, pair),
                gpu_percent: gpu_percent(&current.gpu, record.identity.pid),
            };
            (record.identity, rates)
        })
        .collect()
}

/// The value of the busiest engine type.
pub fn busiest_engine(engines: &GpuEngines) -> f32 {
    engines.values().copied().fold(0.0, f32::max).min(100.0)
}

fn cpu_percent(
    now: &ProcessRecord,
    pair: Option<(&ProcessRecord, Duration)>,
    processors: u32,
) -> Reading<f32> {
    let (before, elapsed) = pair.ok_or(Unavailable::NotMeasuredYet)?;
    let used = now.cpu_ticks.saturating_sub(before.cpu_ticks) as f64 / TICKS_PER_SECOND;
    let available = elapsed.as_secs_f64() * f64::from(processors.max(1));
    Ok((used / available * 100.0).clamp(0.0, 100.0) as f32)
}

fn io_rate(now: &ProcessRecord, pair: Option<(&ProcessRecord, Duration)>) -> Reading<f64> {
    let (before, elapsed) = pair.ok_or(Unavailable::NotMeasuredYet)?;
    let read = now.io_read_bytes.saturating_sub(before.io_read_bytes);
    let written = now.io_write_bytes.saturating_sub(before.io_write_bytes);
    Ok(read.saturating_add(written) as f64 / elapsed.as_secs_f64())
}

fn gpu_percent(gpu: &Reading<HashMap<u32, GpuEngines>>, pid: u32) -> Reading<f32> {
    match gpu {
        Ok(by_pid) => Ok(by_pid.get(&pid).map_or(0.0, busiest_engine)),
        Err(reason) => Err(*reason),
    }
}

#[cfg(test)]
mod tests;
