//! The focal answer above the result list, taken from the results themselves.

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_core::settings::TimeMode;

use crate::time::{Output, relative};

use super::ADD_UNITS;

/// Puts the results for people before those for machines; returns how many are for people.
pub(super) fn people_first(outputs: &mut [Output]) -> usize {
    let machine = |label: &str| label.starts_with("Unix") || label.starts_with("ISO 8601");
    // stable: the order inside each group stays
    outputs.sort_by_key(|output| machine(output.label));
    outputs.iter().filter(|o| !machine(o.label)).count()
}

#[derive(Default)]
pub(super) struct Focal {
    /// A moment: the weekday and date, the time of day, and how far it is from now.
    pub(super) day: String,
    pub(super) clock: String,
    pub(super) relative: String,
    /// A length of time.
    pub(super) words: String,
    /// The line under the answer.
    pub(super) shown_line: String,
}

impl Focal {
    pub(super) fn of(
        mode: TimeMode,
        line: &str,
        outputs: &[Output],
        now: Timestamp,
        local: &TimeZone,
    ) -> Self {
        let value = |label: &str| {
            let found = outputs.iter().find(|o| o.label == label);
            found.map(|o| o.value.clone())
        };
        let mut focal = Self {
            shown_line: line.to_owned(),
            ..Self::default()
        };
        match mode {
            TimeMode::Duration => focal.words = value("Duration").unwrap_or_default(),
            TimeMode::Difference => {
                focal.words = value("Calendar difference").unwrap_or_default();
            }
            TimeMode::Instant | TimeMode::Add => {
                let instant = value("ISO 8601 UTC").and_then(|v| v.parse::<Timestamp>().ok());
                let Some(instant) = instant else {
                    return focal;
                };
                let zoned = instant.to_zoned_datetime(local.clone());
                focal.day = zoned.strftime("%A, %-d %B %Y").to_string();
                focal.clock = zoned.strftime("%H:%M:%S").to_string();
                focal.relative = relative(instant, now);
                let zone = local.iana_name().map(|name| format!("{name}, "));
                let context = format!(
                    "Local time, {}UTC{}",
                    zone.unwrap_or_default(),
                    zoned.strftime("%:z")
                );
                focal.shown_line = match mode {
                    TimeMode::Instant => format!("{context} · {line}"),
                    // a note about the calendar says more than the zone
                    _ if line == ADD_UNITS => context,
                    _ => line.to_owned(),
                };
            }
        }
        focal
    }
}
