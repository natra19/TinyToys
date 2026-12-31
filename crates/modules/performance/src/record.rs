//! The history record on disk and the data its view draws.
//! No Win32 and no Slint; the one thread is
//! [`writer`].

pub(crate) mod day;
pub(crate) mod format;
pub(crate) mod retention;
pub(crate) mod sample;
pub(crate) mod service;
pub(crate) mod store;
pub(crate) mod top;
pub(crate) mod view_model;
pub(crate) mod writer;

use std::sync::Arc;

/// How often the recorder samples.
pub(crate) const STEP: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const STEP_MS: i64 = 10_000;

/// Machine totals of one sample. A value that could not be read is `None`, never 0.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Totals {
    pub(crate) cpu_percent: Option<f32>,
    pub(crate) memory_used_mb: Option<u32>,
    pub(crate) memory_total_mb: Option<u32>,
    /// The highest active time of any disk.
    pub(crate) disk_active_percent: Option<f32>,
    pub(crate) disk_read_bytes_per_s: Option<u64>,
    pub(crate) disk_write_bytes_per_s: Option<u64>,
    pub(crate) receive_bytes_per_s: Option<u64>,
    pub(crate) send_bytes_per_s: Option<u64>,
    /// The busiest engine of the busiest awake adapter.
    pub(crate) gpu_percent: Option<f32>,
}

/// The processes of one image name. The name is all the text a record holds.
#[derive(Clone, PartialEq)]
pub(crate) struct ProcessUse {
    pub(crate) name: Arc<str>,
    pub(crate) cpu_percent: Option<f32>,
    pub(crate) memory_mb: Option<u32>,
    pub(crate) count: u32,
}

/// Leaves out the name: names are never logged.
impl std::fmt::Debug for ProcessUse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProcessUse")
            .field("cpu_percent", &self.cpu_percent)
            .field("memory_mb", &self.memory_mb)
            .field("count", &self.count)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Record {
    /// UTC, milliseconds since 1970.
    pub(crate) time_ms: i64,
    pub(crate) totals: Totals,
    /// The busiest names, from [`top::top_processes`].
    pub(crate) processes: Vec<ProcessUse>,
}

#[cfg(test)]
mod fixtures;
