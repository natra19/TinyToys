//! A record from the recorder's sample. CPU percent is the difference to this consumer's own
//! sample before, so the other consumers of the sampler do not matter.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tt_core::perf::{
    Demand, DeviceData, DeviceSample, Parts, PerfSample, ProcessIdentity, ProcessList,
};

use super::top::{ProcessSample, top_processes};
use super::{ProcessUse, Record, Totals};

/// A sample this long after the one before (sleep, a stall) only sets the baseline.
const MAX_GAP: Duration = Duration::from_secs(20);
/// Too close to the one before for a rate.
const MIN_GAP: Duration = Duration::from_secs(1);
/// 100 ns ticks per second.
const TICKS_PER_SECOND: f64 = 10_000_000.0;

/// What the recorder reads: counters and a plain process list. Nothing that opens a process,
/// a disk or a driver.
pub(crate) fn demand() -> Demand {
    Demand {
        process_snapshot: true,
        parts: Parts {
            cpu: true,
            memory: true,
            disk: true,
            network: true,
            gpu: true,
            ..Parts::default()
        },
        ..Demand::default()
    }
}

struct Baseline {
    at: Instant,
    wall_ms: i64,
    /// CPU ticks by process; `None` if the list could not be read.
    ticks: Option<HashMap<ProcessIdentity, u64>>,
}

#[derive(Default)]
pub(crate) struct Recorder {
    before: Option<Baseline>,
}

impl Recorder {
    /// `None` when this sample only sets the baseline.
    pub(crate) fn take(&mut self, sample: &PerfSample, wall_ms: i64) -> Option<Record> {
        let list = sample
            .processes
            .as_ref()
            .and_then(|list| list.as_ref().ok());
        let elapsed = self
            .before
            .as_ref()
            .map(|before| sample.at.saturating_duration_since(before.at));
        if elapsed.is_some_and(|elapsed| elapsed < MIN_GAP) {
            return None;
        }
        let before = self.before.replace(Baseline {
            at: sample.at,
            wall_ms,
            ticks: list.map(ticks),
        })?;
        let elapsed = elapsed?;
        // a wall clock far ahead of the monotonic one: asleep without the latter counting
        let wall = u64::try_from(wall_ms.saturating_sub(before.wall_ms)).unwrap_or(0);
        if elapsed > MAX_GAP || Duration::from_millis(wall).saturating_sub(elapsed) > MAX_GAP {
            return None;
        }
        Some(Record {
            time_ms: wall_ms,
            totals: totals(&sample.devices),
            processes: list.map_or_else(Vec::new, |list| {
                processes(list, before.ticks.as_ref(), elapsed)
            }),
        })
    }
}

fn ticks(list: &ProcessList) -> HashMap<ProcessIdentity, u64> {
    list.processes
        .iter()
        .map(|process| (process.identity, process.cpu_ticks))
        .collect()
}

fn processes(
    list: &ProcessList,
    before: Option<&HashMap<ProcessIdentity, u64>>,
    elapsed: Duration,
) -> Vec<ProcessUse> {
    let available =
        elapsed.as_secs_f64() * TICKS_PER_SECOND * f64::from(list.logical_processors.max(1));
    top_processes(list.processes.iter().filter_map(|process| {
        let percent = before.map(|before| {
            // one that is new started within the step: all of its time counts
            let earlier = before.get(&process.identity).copied().unwrap_or(0);
            let used = process.cpu_ticks.saturating_sub(earlier) as f64;
            (used / available * 100.0).clamp(0.0, 100.0) as f32
        });
        ProcessSample::from_record(process, percent)
    }))
}

fn totals(devices: &[DeviceSample]) -> Totals {
    let mut totals = Totals::default();
    for device in devices {
        match &device.data {
            DeviceData::Cpu(cpu) => totals.cpu_percent = cpu.total.ok(),
            DeviceData::Memory(memory) => {
                totals.memory_used_mb = memory.used.ok().map(megabytes);
                totals.memory_total_mb = memory.total.ok().map(megabytes);
            }
            DeviceData::Disk(disk) => {
                highest(&mut totals.disk_active_percent, disk.active_percent.ok());
                add(
                    &mut totals.disk_read_bytes_per_s,
                    disk.read_bytes_per_s.ok().map(|bytes| bytes as u64),
                );
                add(
                    &mut totals.disk_write_bytes_per_s,
                    disk.write_bytes_per_s.ok().map(|bytes| bytes as u64),
                );
            }
            DeviceData::Network(network) => {
                let bytes = |bits: f64| (bits / 8.0) as u64;
                add(
                    &mut totals.receive_bytes_per_s,
                    network.receive_bits_per_s.ok().map(bytes),
                );
                add(
                    &mut totals.send_bytes_per_s,
                    network.send_bits_per_s.ok().map(bytes),
                );
            }
            DeviceData::Gpu(gpu) => highest(&mut totals.gpu_percent, gpu.utilization.ok()),
            DeviceData::Battery(_) => {}
        }
    }
    totals
}

fn highest(so_far: &mut Option<f32>, value: Option<f32>) {
    if let Some(value) = value {
        *so_far = Some(so_far.map_or(value, |highest| highest.max(value)));
    }
}

fn add(sum: &mut Option<u64>, value: Option<u64>) {
    if let Some(value) = value {
        *sum = Some(sum.unwrap_or(0).saturating_add(value));
    }
}

fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes.saturating_add(1 << 19) >> 20).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
