//! The busiest processes of one sample, summed by image name: the top five by CPU and the top
//! five by private working set, joined.

use std::collections::HashMap;

use tt_core::perf::ProcessRecord;

use super::ProcessUse;
use super::format::image_name;

const TOP: usize = 5;
const BYTES_PER_MB: u64 = 1 << 20;

/// What the history takes from one process. It has no room for a path, a command line or a
/// title.
#[derive(Clone, Copy)]
pub(crate) struct ProcessSample<'a> {
    pub(crate) name: &'a str,
    /// Average over the step, share of all logical processors.
    pub(crate) cpu_percent: Option<f32>,
    pub(crate) memory_bytes: Option<u64>,
}

impl<'a> ProcessSample<'a> {
    /// `None` for the idle process, whose CPU time is the time nothing ran.
    pub(crate) fn from_record(record: &'a ProcessRecord, cpu_percent: Option<f32>) -> Option<Self> {
        (record.identity.pid != 0).then(|| Self {
            name: &record.name,
            cpu_percent,
            memory_bytes: Some(record.private_working_set),
        })
    }
}

struct Sum<'a> {
    name: &'a str,
    cpu_percent: Option<f32>,
    memory_bytes: Option<u64>,
    count: u32,
}

/// Ordered by CPU, then memory, the highest first. Names differing only in case are one; a
/// value is missing only when no process of the name has it.
pub(crate) fn top_processes<'a>(
    samples: impl IntoIterator<Item = ProcessSample<'a>>,
) -> Vec<ProcessUse> {
    let mut by_name: HashMap<String, Sum<'a>> = HashMap::new();
    for sample in samples {
        let name = image_name(sample.name);
        if name.is_empty() {
            continue;
        }
        let sum = by_name.entry(name.to_lowercase()).or_insert(Sum {
            name,
            cpu_percent: None,
            memory_bytes: None,
            count: 0,
        });
        sum.cpu_percent = add(sum.cpu_percent, sample.cpu_percent, |a, b| a + b);
        sum.memory_bytes = add(sum.memory_bytes, sample.memory_bytes, u64::saturating_add);
        sum.count += 1;
    }
    let mut sums: Vec<Sum<'a>> = by_name.into_values().collect();

    // Ties go by name, so that the choice does not depend on the hash map's order.
    sums.sort_by(|a, b| a.name.cmp(b.name));
    let mut chosen = vec![false; sums.len()];
    let by_cpu = leaders(&sums, |sum| sum.cpu_percent.map(f64::from));
    let by_memory = leaders(&sums, |sum| sum.memory_bytes.map(|bytes| bytes as f64));
    for index in by_cpu.into_iter().chain(by_memory) {
        chosen[index] = true;
    }

    let mut top: Vec<ProcessUse> = sums
        .into_iter()
        .zip(chosen)
        .filter(|(_, chosen)| *chosen)
        .map(|(sum, _)| ProcessUse {
            name: sum.name.into(),
            cpu_percent: sum.cpu_percent,
            memory_mb: sum.memory_bytes.map(megabytes),
            count: sum.count,
        })
        .collect();
    // `None` orders below every value.
    top.sort_by(|a, b| {
        b.cpu_percent
            .partial_cmp(&a.cpu_percent)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.memory_mb.cmp(&a.memory_mb))
    });
    top
}

fn add<T: Copy>(sum: Option<T>, value: Option<T>, plus: impl Fn(T, T) -> T) -> Option<T> {
    match (sum, value) {
        (Some(sum), Some(value)) => Some(plus(sum, value)),
        (sum, value) => sum.or(value),
    }
}

/// The indexes of the highest values; names without the value are not ranked.
fn leaders(sums: &[Sum<'_>], value: impl Fn(&Sum<'_>) -> Option<f64>) -> Vec<usize> {
    let mut ranked: Vec<(usize, f64)> = sums
        .iter()
        .enumerate()
        .filter_map(|(index, sum)| value(sum).map(|value| (index, value)))
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked
        .into_iter()
        .take(TOP)
        .map(|(index, _)| index)
        .collect()
}

fn megabytes(bytes: u64) -> u32 {
    u32::try_from(bytes.saturating_add(BYTES_PER_MB / 2) / BYTES_PER_MB).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
