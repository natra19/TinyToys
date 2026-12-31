//! The words of the History view: times in the local zone, the moment panel and its table.

use tt_core::convert::LocalTime;

use crate::format::{MISSING, bits_per_second, bytes, bytes_per_second, percent, used_of};
use crate::record::view_model::Marks;
use crate::record::{ProcessUse, Totals};

pub(crate) const HIGH_CPU: &str = "High CPU";
pub(crate) const HIGH_MEMORY: &str = "High memory";
pub(crate) const COST: &str = "TinyToys checks CPU, memory, disk, network, GPU and the busiest \
processes every 10 seconds, also while this window is closed. This uses a little CPU and battery. \
The record stays on this PC and takes about 1 MB a day.";

const DAY_MS: i64 = 86_400_000;
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MIB: u64 = 1024 * 1024;

/// UTC milliseconds to the local clock.
pub(crate) type Zone<'a> = &'a dyn Fn(i64) -> Option<LocalTime>;

/// Days since 1970-01-01 of a date.
fn days(time: LocalTime) -> i64 {
    let month = i64::from(time.month);
    let year = i64::from(time.year) - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + i64::from(time.day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// The wall clock as milliseconds, without its zone.
fn wall_ms(time: LocalTime) -> i64 {
    let seconds = i64::from(time.hour) * 3600 + i64::from(time.minute) * 60;
    days(time) * DAY_MS + (seconds + i64::from(time.second)) * 1000
}

fn month(time: LocalTime) -> &'static str {
    MONTHS[usize::from(time.month.clamp(1, 12)) - 1]
}

fn weekday(time: LocalTime) -> &'static str {
    // 1970-01-01 was a Thursday
    WEEKDAYS[(days(time) + 4).rem_euclid(7) as usize]
}

fn day(time: LocalTime) -> String {
    format!("{} {}", time.day, month(time))
}

fn clock(time: LocalTime) -> String {
    format!("{:02}:{:02}", time.hour, time.minute)
}

/// ` UTC+01:00` for a time the local clock shows twice (the end of summer time), else empty.
fn offset_if_repeated(time_ms: i64, zone: Zone<'_>) -> String {
    let Some(shown) = zone(time_ms).map(wall_ms) else {
        return String::new();
    };
    // zones move by an hour, one by half an hour
    let repeated = [-3_600_000, -1_800_000, 1_800_000, 3_600_000]
        .iter()
        .any(|step| zone(time_ms + step).map(wall_ms) == Some(shown));
    if !repeated {
        return String::new();
    }
    let minutes = (shown - time_ms.div_euclid(1000) * 1000) / 60_000;
    let sign = if minutes < 0 { '-' } else { '+' };
    let minutes = minutes.abs();
    format!(" UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// `Tue 29 Dec, 14:32:10`.
pub(crate) fn moment_time(time_ms: i64, zone: Zone<'_>) -> String {
    let Some(at) = zone(time_ms) else {
        return MISSING.to_owned();
    };
    format!(
        "{} {}, {}:{:02}{}",
        weekday(at),
        day(at),
        clock(at),
        at.second,
        offset_if_repeated(time_ms, zone)
    )
}

/// `Peak of 14:30 to 14:36`, with the days when they differ.
pub(crate) fn peak_range(from_ms: i64, to_ms: i64, zone: Zone<'_>) -> String {
    let (Some(from), Some(to)) = (zone(from_ms), zone(to_ms)) else {
        return String::new();
    };
    if days(from) == days(to) {
        format!("Peak of {} to {}", clock(from), clock(to))
    } else {
        format!(
            "Peak of {} {} to {} {}",
            day(from),
            clock(from),
            day(to),
            clock(to)
        )
    }
}

/// A label of the time axis: the clock up to a day and a half, then the weekday with the
/// clock, and from four days only the date.
pub(crate) fn axis_label(time_ms: i64, length_ms: i64, zone: Zone<'_>) -> String {
    let Some(at) = zone(time_ms) else {
        return String::new();
    };
    if length_ms <= DAY_MS * 3 / 2 {
        clock(at)
    } else if length_ms < 4 * DAY_MS {
        format!("{} {}", weekday(at), clock(at))
    } else {
        day(at)
    }
}

/// A label and its value in the moment panel.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Part {
    pub(crate) label: &'static str,
    pub(crate) value: String,
}

fn part(label: &'static str, value: String) -> Part {
    Part { label, value }
}

fn or_dash<T>(value: Option<T>, format: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| MISSING.to_owned(), format)
}

fn memory(totals: &Totals) -> String {
    let total = totals
        .memory_total_mb
        .map(|mb| u64::from(mb) * MIB)
        .ok_or(tt_core::perf::Unavailable::NotReported);
    or_dash(totals.memory_used_mb, |used| {
        used_of(u64::from(used) * MIB, total)
    })
}

fn rate(value: Option<u64>) -> String {
    or_dash(value, |value| bytes_per_second(value as f64))
}

fn bits(value: Option<u64>) -> String {
    or_dash(value, |value| bits_per_second(value as f64 * 8.0))
}

fn disk(totals: &Totals, narrow: bool) -> String {
    let active = or_dash(totals.disk_active_percent, percent);
    let (read, write) = (totals.disk_read_bytes_per_s, totals.disk_write_bytes_per_s);
    if narrow {
        let both = read.zip(write).map(|(r, w)| r.saturating_add(w));
        format!("{active}, {}", rate(both))
    } else {
        format!("{active}, read {}, write {}", rate(read), rate(write))
    }
}

/// The totals of one record in the lines of the panel.
pub(crate) fn totals_lines(totals: &Totals, narrow: bool) -> Vec<Vec<Part>> {
    let cpu = part("CPU", or_dash(totals.cpu_percent, percent));
    let memory = part("Memory", memory(totals));
    let disk = part("Disk", disk(totals, narrow));
    let receive = part("Receive", bits(totals.receive_bytes_per_s));
    let send = part("Send", bits(totals.send_bytes_per_s));
    let gpu = part("GPU", or_dash(totals.gpu_percent, percent));
    if narrow {
        vec![vec![cpu, memory], vec![disk, receive], vec![send, gpu]]
    } else {
        vec![vec![cpu, memory], vec![disk], vec![receive, send, gpu]]
    }
}

/// What a screen reader hears for the pointed time.
pub(crate) fn spoken(time: &str, totals: &Totals, marks: Marks) -> String {
    let mut parts = vec![time.to_owned()];
    parts.extend(
        totals_lines(totals, false)
            .into_iter()
            .flatten()
            .map(|p| format!("{} {}", p.label, p.value)),
    );
    if marks.high_cpu {
        parts.push(HIGH_CPU.to_owned());
    }
    if marks.high_memory {
        parts.push(HIGH_MEMORY.to_owned());
    }
    parts.join(", ")
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Busy {
    pub(crate) name: String,
    pub(crate) cpu: String,
    pub(crate) memory: String,
    pub(crate) label: String,
}

/// The rows of `Busiest then`: the most CPU first, then the most memory.
pub(crate) fn busiest(processes: &[ProcessUse]) -> Vec<Busy> {
    let mut sorted: Vec<&ProcessUse> = processes.iter().collect();
    sorted.sort_by(|a, b| {
        let cpu = |p: &ProcessUse| p.cpu_percent.unwrap_or(-1.0);
        cpu(b)
            .total_cmp(&cpu(a))
            .then(b.memory_mb.cmp(&a.memory_mb))
            .then(a.name.cmp(&b.name))
    });
    sorted
        .into_iter()
        .map(|p| {
            let name = if p.count > 1 {
                format!("{} ({})", p.name, p.count)
            } else {
                p.name.to_string()
            };
            let cpu = or_dash(p.cpu_percent, percent);
            let memory = or_dash(p.memory_mb, |mb| bytes(u64::from(mb) * MIB));
            let label = format!("{name}, CPU {cpu}, memory {memory}");
            Busy {
                name,
                cpu,
                memory,
                label,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;
