//! Moving the moment, typing it, and copying it.

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan};

use tt_core::settings::Place;

use super::places::{Places, time_zone};
use crate::clock::{self, Answer, Pick};
use crate::error::TimeError;

/// A keyboard move along real time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Left, Right: to the previous or next quarter hour of the home clock.
    PreviousQuarter,
    NextQuarter,
    /// Ctrl+Left, Ctrl+Right.
    PreviousHour,
    NextHour,
    /// PageUp, PageDown: the same home clock time a day earlier or later.
    PreviousDay,
    NextDay,
}

/// The moment after a move; unchanged at the limits of the supported years. Never asks.
pub fn step(moment: Timestamp, step: Step, home: &Place) -> Timestamp {
    let tz = time_zone(home);
    match step {
        Step::PreviousQuarter => boundary(moment, &tz, 15, false),
        Step::NextQuarter => boundary(moment, &tz, 15, true),
        Step::PreviousHour => whole_hour(moment, &tz, false),
        Step::NextHour => whole_hour(moment, &tz, true),
        Step::PreviousDay => day(moment, tz, -1, clock_time(moment, home)),
        Step::NextDay => day(moment, tz, 1, clock_time(moment, home)),
    }
}

/// The time on the clock of `place`.
pub fn clock_time(moment: Timestamp, place: &Place) -> Time {
    moment.to_zoned_datetime(time_zone(place)).time()
}

/// A day move to the clock time `wanted`, which an earlier move may have had to leave.
pub fn step_day(moment: Timestamp, forward: bool, home: &Place, wanted: Time) -> Timestamp {
    day(
        moment,
        time_zone(home),
        if forward { 1 } else { -1 },
        wanted,
    )
}

fn boundary(moment: Timestamp, tz: &TimeZone, minutes: i64, forward: bool) -> Timestamp {
    let local = moment.to_zoned_datetime(tz.clone());
    let length = minutes * 60;
    let into = (i64::from(local.minute()) * 60 + i64::from(local.second())) % length;
    let fraction = i64::from(local.subsec_nanosecond());
    let past = SignedDuration::new(into, fraction as i32);
    let delta = if forward {
        SignedDuration::from_secs(length) - past
    } else if past.is_zero() {
        SignedDuration::from_secs(-length)
    } else {
        -past
    };
    moment.checked_add(delta).unwrap_or(moment)
}

/// A half-hour clock change can leave the next boundary at `:30`; go on to the one after.
fn whole_hour(moment: Timestamp, tz: &TimeZone, forward: bool) -> Timestamp {
    let mut next = boundary(moment, tz, 60, forward);
    for _ in 0..2 {
        if next.to_zoned_datetime(tz.clone()).minute() == 0 {
            break;
        }
        next = boundary(next, tz, 60, forward);
    }
    next
}

/// The clock time `wanted` on the nearest day in that direction that has it: a whole day can be
/// skipped, and adding one day then lands where it started.
fn day(moment: Timestamp, tz: TimeZone, direction: i64, wanted: Time) -> Timestamp {
    let from = moment.to_zoned_datetime(tz.clone()).date();
    (1..=2)
        .filter_map(|days| from.checked_add((direction * days).days()).ok())
        .filter_map(|date| {
            tz.to_ambiguous_zoned_datetime(date.to_datetime(wanted))
                .compatible()
                .ok()
        })
        .find(|to| to.date() != from)
        .map_or(moment, |to| to.timestamp())
}

/// The typed `YYYY-MM-DD` and `HH:MM` on the clock of `place`. Keep the previous moment while
/// the answer is a question.
pub fn typed_moment(
    date: &str,
    time: &str,
    place: &Place,
    pick: Option<Pick>,
) -> Result<Answer<Timestamp>, TimeError> {
    let date = read_date(date.trim())?;
    let time = read_time(time.trim())?;
    clock::typed(date.to_datetime(time), &time_zone(place), &place.name, pick)
}

/// Digits separated by `separator`, each group exactly as long as its width.
fn groups(text: &str, separator: char, widths: &[usize]) -> Option<Vec<i16>> {
    let parts: Vec<&str> = text.split(separator).collect();
    if parts.len() != widths.len() {
        return None;
    }
    parts
        .iter()
        .zip(widths)
        .map(|(part, width)| {
            (part.len() == *width && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse().ok())
                .flatten()
        })
        .collect()
}

fn read_date(text: &str) -> Result<Date, TimeError> {
    let (sign, rest) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text),
    };
    let parts = groups(rest, '-', &[4, 2, 2]).ok_or(TimeError::ZoneFields)?;
    Date::new(sign * parts[0], parts[1] as i8, parts[2] as i8)
        .map_err(|_| TimeError::NoSuchDateTime)
}

fn read_time(text: &str) -> Result<Time, TimeError> {
    let parts = groups(text, ':', &[2, 2]).ok_or(TimeError::ZoneFields)?;
    Time::new(parts[0] as i8, parts[1] as i8, 0, 0).map_err(|_| TimeError::NoSuchDateTime)
}

/// One line per place in list order: `Hanoi: Sun 2027-03-14 23:00 (UTC+07:00)`, CRLF between.
pub fn copy_text(places: &Places, moment: Timestamp) -> String {
    places
        .list()
        .iter()
        .map(|place| {
            let local = moment.to_zoned_datetime(time_zone(place));
            format!(
                "{}: {} {} ({})",
                place.name,
                clock::day_label(&local),
                clock::hour_minute(local.datetime()),
                clock::utc_offset(local.offset())
            )
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}
