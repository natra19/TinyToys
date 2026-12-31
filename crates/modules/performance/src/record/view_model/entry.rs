//! A record as the view holds it: thirty days of them have to stay small, so the numbers are
//! packed and the process list is there only for short loads.

use std::num::NonZeroU32;

use crate::record::{ProcessUse, Record, Totals};

pub(crate) struct Entry {
    pub(crate) time_ms: i64,
    /// CPU, memory used, disk active, read, write, receive, send, GPU; NaN for none. An
    /// `f32` keeps percentages and memory in MB exactly and rates to seven digits.
    values: [f32; 8],
    memory_total_mb: Option<NonZeroU32>,
    processes: Option<Box<[ProcessUse]>>,
}

impl Entry {
    pub(crate) fn new(record: Record, keep_processes: bool) -> Self {
        let totals = record.totals;
        let mb = |value: Option<u32>| value.map(|value| value as f32);
        let rate = |value: Option<u64>| value.map(|value| value as f32);
        let values = [
            totals.cpu_percent,
            mb(totals.memory_used_mb),
            totals.disk_active_percent,
            rate(totals.disk_read_bytes_per_s),
            rate(totals.disk_write_bytes_per_s),
            rate(totals.receive_bytes_per_s),
            rate(totals.send_bytes_per_s),
            totals.gpu_percent,
        ];
        Self {
            time_ms: record.time_ms,
            values: values.map(|value| value.unwrap_or(f32::NAN)),
            memory_total_mb: totals.memory_total_mb.and_then(NonZeroU32::new),
            processes: keep_processes.then(|| record.processes.into_boxed_slice()),
        }
    }

    pub(crate) fn totals(&self) -> Totals {
        let [cpu, memory, disk, read, write, receive, send, gpu] =
            self.values.map(|value| (!value.is_nan()).then_some(value));
        let rate = |value: Option<f32>| value.map(|value| value as u64);
        Totals {
            cpu_percent: cpu,
            memory_used_mb: memory.map(|value| value as u32),
            memory_total_mb: self.memory_total_mb.map(NonZeroU32::get),
            disk_active_percent: disk,
            disk_read_bytes_per_s: rate(read),
            disk_write_bytes_per_s: rate(write),
            receive_bytes_per_s: rate(receive),
            send_bytes_per_s: rate(send),
            gpu_percent: gpu,
        }
    }

    /// `None` when the list was not kept: it is read from the file when asked for.
    pub(crate) fn processes(&self) -> Option<&[ProcessUse]> {
        self.processes.as_deref()
    }
}
