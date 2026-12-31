//! What the History view draws: one column per pixel of a time range, marks, the moment under
//! the pointer and the jumps between high points.

mod entry;
pub(crate) mod range;

use super::{Record, STEP_MS, Totals};
use entry::Entry;
use range::TimeRange;

/// A record is high at this share of CPU or of memory.
pub(crate) const HIGH_PERCENT: f32 = 90.0;
/// Records further apart than this have a gap between them.
pub(crate) const MAX_STEP_MS: i64 = 2 * STEP_MS;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Series {
    Cpu,
    /// Used, in MB.
    Memory,
    DiskActive,
    DiskRead,
    DiskWrite,
    Receive,
    Send,
    Gpu,
}

impl Series {
    pub(crate) const ALL: [Self; 8] = [
        Self::Cpu,
        Self::Memory,
        Self::DiskActive,
        Self::DiskRead,
        Self::DiskWrite,
        Self::Receive,
        Self::Send,
        Self::Gpu,
    ];

    pub(crate) fn value(self, totals: &Totals) -> Option<f64> {
        let rate = |rate: Option<u64>| rate.map(|rate| rate as f64);
        match self {
            Self::Cpu => totals.cpu_percent.map(f64::from),
            Self::Memory => totals.memory_used_mb.map(f64::from),
            Self::DiskActive => totals.disk_active_percent.map(f64::from),
            Self::DiskRead => rate(totals.disk_read_bytes_per_s),
            Self::DiskWrite => rate(totals.disk_write_bytes_per_s),
            Self::Receive => rate(totals.receive_bytes_per_s),
            Self::Send => rate(totals.send_bytes_per_s),
            Self::Gpu => totals.gpu_percent.map(f64::from),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Marks {
    pub(crate) high_cpu: bool,
    pub(crate) high_memory: bool,
}

impl Marks {
    pub(crate) fn of(totals: &Totals) -> Self {
        let high_memory = match (totals.memory_used_mb, totals.memory_total_mb) {
            (Some(used), Some(total)) if total > 0 => {
                f64::from(used) * 100.0 >= f64::from(total) * f64::from(HIGH_PERCENT)
            }
            _ => false,
        };
        Self {
            high_cpu: totals.cpu_percent.is_some_and(|cpu| cpu >= HIGH_PERCENT),
            high_memory,
        }
    }

    fn any(self) -> bool {
        self.high_cpu || self.high_memory
    }
}

/// The area of a column is the average, the line above it the highest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Level {
    pub(crate) average: f64,
    pub(crate) highest: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Column {
    /// In the order of [`Series::ALL`]; `None` is a hole.
    levels: [Option<Level>; Series::ALL.len()],
    pub(crate) memory_total_mb: Option<u32>,
    /// The record with the highest CPU: the one the moment panel shows.
    pub(crate) peak: Option<usize>,
    /// The times of the first and last record; `None` over a gap.
    pub(crate) span_ms: Option<(i64, i64)>,
    pub(crate) records: u32,
    pub(crate) marks: Marks,
}

impl Column {
    pub(crate) fn level(&self, series: Series) -> Option<Level> {
        self.levels[series as usize]
    }
}

#[derive(Clone, Copy, Default)]
struct Sum {
    total: f64,
    highest: f64,
    count: u32,
}

#[derive(Clone, Copy, Default)]
struct Bucket {
    sums: [Sum; Series::ALL.len()],
    memory_total_mb: Option<u32>,
    peak: Option<(usize, Option<f32>)>,
    span_ms: Option<(i64, i64)>,
    records: u32,
    marks: Marks,
}

impl Bucket {
    fn add(&mut self, index: usize, entry: &Entry) {
        let totals = entry.totals();
        for (sum, series) in self.sums.iter_mut().zip(Series::ALL) {
            if let Some(value) = series.value(&totals) {
                sum.highest = if sum.count == 0 {
                    value
                } else {
                    sum.highest.max(value)
                };
                sum.total += value;
                sum.count += 1;
            }
        }
        self.memory_total_mb = totals.memory_total_mb.or(self.memory_total_mb);
        let cpu = totals.cpu_percent;
        // `None` orders below every value; the earliest of equals stays.
        if self.peak.is_none_or(|(_, best)| cpu > best) {
            self.peak = Some((index, cpu));
        }
        let first = self.span_ms.map_or(entry.time_ms, |(first, _)| first);
        self.span_ms = Some((first, entry.time_ms));
        self.records += 1;
        let marks = Marks::of(&totals);
        self.marks.high_cpu |= marks.high_cpu;
        self.marks.high_memory |= marks.high_memory;
    }

    fn column(self) -> Column {
        Column {
            levels: self.sums.map(|sum| {
                (sum.count > 0).then(|| Level {
                    average: sum.total / f64::from(sum.count),
                    highest: sum.highest,
                })
            }),
            memory_total_mb: self.memory_total_mb,
            peak: self.peak.map(|(index, _)| index),
            span_ms: self.span_ms,
            records: self.records,
            marks: self.marks,
        }
    }
}

/// The loaded records, one per 10 s slot, oldest first.
pub(crate) struct Timeline {
    records: Vec<Entry>,
    /// The peak record of each run of high records.
    highs: Vec<usize>,
}

/// Takes the records one by one, so that a long read never holds them in full.
pub(crate) struct Builder {
    records: Vec<Entry>,
    keep_processes: bool,
}

impl Builder {
    pub(crate) fn push(&mut self, record: Record) {
        self.records.push(Entry::new(record, self.keep_processes));
    }

    /// Takes the records in the order they were written: of two in one slot, which a clock
    /// set back produces, the later written one is kept.
    pub(crate) fn finish(self) -> Timeline {
        let mut records = self.records;
        let slot = |entry: &Entry| entry.time_ms.div_euclid(STEP_MS);
        // Stable, so that equal slots keep the written order.
        if !records.is_sorted_by_key(slot) {
            records.sort_by_key(slot);
        }
        records.dedup_by(|later, kept| {
            let same = slot(later) == slot(kept);
            if same {
                std::mem::swap(later, kept);
            }
            same
        });
        records.shrink_to_fit();
        let highs = high_points(&records);
        Timeline { records, highs }
    }
}

impl Timeline {
    pub(crate) fn builder(keep_processes: bool) -> Builder {
        Builder {
            records: Vec::new(),
            keep_processes,
        }
    }

    /// Of records with their process lists.
    #[cfg(test)]
    pub(crate) fn new(records: Vec<Record>) -> Self {
        let mut builder = Self::builder(true);
        for record in records {
            builder.push(record);
        }
        builder.finish()
    }

    pub(crate) fn records(&self) -> &[Entry] {
        &self.records
    }

    /// The heap the timeline itself takes, without process lists and their names.
    #[cfg(test)]
    pub(crate) fn held_bytes(&self) -> usize {
        self.records.capacity() * size_of::<Entry>() + self.highs.capacity() * size_of::<usize>()
    }

    pub(crate) fn oldest_ms(&self) -> Option<i64> {
        self.records.first().map(|record| record.time_ms)
    }

    /// `width` columns over `range`. When a column is shorter than the step, a record fills
    /// every column of the time it covers, so that zooming in leaves no false holes.
    pub(crate) fn columns(&self, range: TimeRange, width: u32) -> Vec<Column> {
        let width = i64::from(width);
        let length = range.len_ms();
        let mut buckets = vec![Bucket::default(); width.max(0) as usize];
        if width <= 0 || length <= 0 {
            return buckets.into_iter().map(Bucket::column).collect();
        }
        let spread = length / width < MAX_STEP_MS;
        let column = |time: i64| ((time - range.start_ms) * width / length).clamp(0, width - 1);
        let from = self
            .records
            .partition_point(|record| record.time_ms <= range.start_ms);
        for (index, record) in self.records.iter().enumerate().skip(from) {
            // A record stands for the time that ends at its own.
            let last = record.time_ms - 1;
            let first = if spread {
                self.covered_from(index)
            } else {
                last
            };
            if first >= range.end_ms {
                break;
            }
            for at in column(first)..=column(last) {
                buckets[at as usize].add(index, record);
            }
        }
        buckets.into_iter().map(Bucket::column).collect()
    }

    /// A record holds the average since the sample before it.
    fn covered_from(&self, index: usize) -> i64 {
        let time = self.records[index].time_ms;
        index
            .checked_sub(1)
            .map(|before| self.records[before].time_ms)
            .filter(|before| time - before <= MAX_STEP_MS)
            .unwrap_or(time - STEP_MS)
    }

    /// The peak of the nearest high stretch before `time_ms`.
    pub(crate) fn previous_high(&self, time_ms: i64) -> Option<usize> {
        let before = self
            .highs
            .partition_point(|&index| self.records[index].time_ms < time_ms);
        before.checked_sub(1).map(|at| self.highs[at])
    }

    /// The peak of the nearest high stretch after `time_ms`.
    pub(crate) fn next_high(&self, time_ms: i64) -> Option<usize> {
        let at = self
            .highs
            .partition_point(|&index| self.records[index].time_ms <= time_ms);
        self.highs.get(at).copied()
    }
}

/// One record for each stretch of high records without a gap: the one with the most CPU,
/// then memory.
fn high_points(records: &[Entry]) -> Vec<usize> {
    let weight = |index: usize| {
        let totals = records[index].totals();
        (totals.cpu_percent, totals.memory_used_mb)
    };
    let mut points: Vec<usize> = Vec::new();
    let mut last_high: Option<i64> = None;
    for (index, record) in records.iter().enumerate() {
        if !Marks::of(&record.totals()).any() {
            last_high = None;
            continue;
        }
        let joined = last_high.is_some_and(|last| record.time_ms - last <= MAX_STEP_MS);
        match points.last_mut() {
            Some(best) if joined => {
                if weight(index) > weight(*best) {
                    *best = index;
                }
            }
            _ => points.push(index),
        }
        last_high = Some(record.time_ms);
    }
    points
}

#[cfg(test)]
mod tests;
