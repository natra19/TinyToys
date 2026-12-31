//! Value texts, copy text and dialog texts.

use std::time::Duration;

use tt_core::perf::Reading;

use crate::history::axis_max;
use crate::list::{Row, RowKind};

mod dialog;

pub use dialog::{
    CANCEL, CLOSE, Dialog, OPEN_TASK_MANAGER, Target, end_dialog, end_tree_dialog, no_access_dialog,
};

/// Beside the name of an app whose window stopped answering.
pub const NOT_RESPONDING: &str = "Not responding";

/// Shown for a value that cannot be read, with [`tt_core::perf::Unavailable::hint`].
pub const MISSING: &str = "—";

const KIB: f64 = 1024.0;
const COPY_HEADER: &str = "Name\tPID\tCPU\tMemory\tI/O\tGPU";

/// The text of a value, or `—`.
pub fn or_dash<T: Copy>(value: Reading<T>, format: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|_| MISSING.to_owned(), format)
}

/// A whole percentage, as graphs and the status line show it.
pub fn percent(value: f32) -> String {
    format!("{value:.0} %")
}

/// A percentage with one decimal, as the process list shows it.
pub fn share(value: f32) -> String {
    format!("{value:.1} %")
}

/// Binary KB, MB or GB.
pub fn bytes(value: u64) -> String {
    binary(value as f64)
}

/// `9.3 of 15.7 GB`, both in the unit of the total; only the used part without a total.
pub fn used_of(used: u64, total: Reading<u64>) -> String {
    let Ok(total) = total else {
        return bytes(used);
    };
    let (scaled, unit) = binary_unit(total as f64);
    let used = used as f64 * scaled / (total as f64).max(1.0);
    format!("{} of {} {unit}", short(used), short(scaled))
}

pub fn bytes_per_second(value: f64) -> String {
    format!("{}/s", binary(value))
}

fn binary(value: f64) -> String {
    let (scaled, unit) = binary_unit(value);
    format!("{} {unit}", short(scaled))
}

fn binary_unit(value: f64) -> (f64, &'static str) {
    if value < KIB * KIB {
        (value / KIB, "KB")
    } else if value < KIB * KIB * KIB {
        (value / (KIB * KIB), "MB")
    } else {
        (value / (KIB * KIB * KIB), "GB")
    }
}

/// One decimal below 100, none for whole numbers.
fn short(value: f64) -> String {
    let text = if value < 100.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    text.strip_suffix(".0").unwrap_or(&text).to_owned()
}

/// Kbps or Mbps, in bits.
pub fn bits_per_second(value: f64) -> String {
    if value < 1_000_000.0 {
        format!("{} Kbps", short(value / 1_000.0))
    } else {
        format!("{} Mbps", short(value / 1_000_000.0))
    }
}

/// The top of a disk graph: the raw value and its label, rounded in the unit shown.
pub fn byte_rate_axis(highest: f64) -> (f64, String) {
    let (scaled, unit) = binary_unit(highest);
    let top = axis_max(scaled);
    let factor = match unit {
        "KB" => KIB,
        "MB" => KIB * KIB,
        _ => KIB * KIB * KIB,
    };
    (top * factor, format!("{} {unit}/s", short(top)))
}

/// The top of a network graph.
pub fn bit_rate_axis(highest: f64) -> (f64, String) {
    let factor = if highest < 1_000_000.0 {
        1_000.0
    } else {
        1_000_000.0
    };
    let top = axis_max(highest / factor) * factor;
    (top, bits_per_second(top))
}

pub fn rpm(value: u32) -> String {
    format!("{value} rpm")
}

pub fn watts(value: f32) -> String {
    format!("{value:.1} W")
}

pub fn gigahertz(megahertz: u32) -> String {
    format!("{:.2} GHz", f64::from(megahertz) / 1_000.0)
}

pub fn celsius(value: f32) -> String {
    format!("{value:.0} °C")
}

/// Days, hours, minutes and seconds as `d:hh:mm:ss`.
pub fn uptime(value: Duration) -> String {
    let seconds = value.as_secs();
    format!(
        "{}:{:02}:{:02}:{:02}",
        seconds / 86_400,
        seconds / 3_600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// What reading a graph point says, for example `12 s ago: 34 %`.
pub fn graph_point(age: Duration, value: &str) -> String {
    format!("{} s ago: {value}", age.as_secs_f64().round())
}

/// The name column: a group shows its count.
pub fn row_name(row: &Row) -> String {
    match row.kind {
        RowKind::Group { count, .. } => format!("{} ({count})", row.name),
        RowKind::Process | RowKind::Member => row.name.clone(),
    }
}

/// The header and values of one row, tab-separated; a group copies its total row.
pub fn copy_text(row: &Row) -> String {
    let name = row_name(row).replace(['\t', '\r', '\n'], " ");
    let values = [
        name,
        row.pid.map(|pid| pid.to_string()).unwrap_or_default(),
        or_dash(row.cpu, share),
        or_dash(row.memory, bytes),
        or_dash(row.io, bytes_per_second),
        or_dash(row.gpu, share),
    ];
    format!("{COPY_HEADER}\n{}", values.join("\t"))
}

#[cfg(test)]
mod tests;
