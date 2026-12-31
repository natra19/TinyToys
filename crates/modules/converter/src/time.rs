//! The Time tab: timestamps and dates, durations, differences, adding and subtracting.

mod calendar;
mod duration;
mod instant;
mod parse;

#[cfg(test)]
mod tests;

pub use calendar::{Added, Difference, Operation, add_subtract, difference};
pub use duration::duration;
pub use instant::{InstantReading, NumberUnit, instant_outputs, read_instant, relative};

/// One line of a result list; `value` is what Enter copies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub label: &'static str,
    pub value: String,
}

fn output(label: &'static str, value: impl Into<String>) -> Output {
    Output {
        label,
        value: value.into(),
    }
}

/// `1 day`, `2 days`.
fn counted(count: i64, unit: &str) -> String {
    let plural = if count == 1 || count == -1 { "" } else { "s" };
    format!("{count} {unit}{plural}")
}
