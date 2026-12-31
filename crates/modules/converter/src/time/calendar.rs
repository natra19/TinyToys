//! Difference between two local times, and adding or subtracting on the calendar.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Span, Timestamp, Unit, ZonedDateTime};

use super::instant::iso_local;
use super::parse;
use super::{Output, counted, output};
use crate::clock::{self, Answer, Local, Pick};
use crate::error::TimeError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Difference {
    /// Set when To is before From; the outputs then show the length.
    pub note: Option<&'static str>,
    pub outputs: Vec<Output>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    Add,
    Subtract,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    pub notes: Vec<&'static str>,
    pub outputs: Vec<Output>,
}

const BACKWARDS: &str = "To is before From.";
const MONTH_END: &str = "Limited to the end of the month.";
const SKIPPED: &str = "That local time is skipped by a clock change, so it was moved forward.";
const REPEATED: &str = "That local time happens twice, so the earlier one was used.";

/// `from` and `to` are local dates or date-times; `picks` answers earlier questions about them.
pub fn difference(
    from: &str,
    to: &str,
    picks: [Option<Pick>; 2],
    local: &TimeZone,
) -> Result<Answer<Difference>, TimeError> {
    let fields = [parse::local_field(from)?, parse::local_field(to)?];
    let mut instants = [Timestamp::UNIX_EPOCH; 2];
    for (field, typed) in fields.into_iter().enumerate() {
        match clock::typed(typed, local, &clock::zone_name(local), picks[field])? {
            Answer::Ready(instant) => instants[field] = instant,
            Answer::Choose(mut choice) => {
                choice.field = field;
                return Ok(Answer::Choose(choice));
            }
        }
    }
    let [from, to] = instants;
    let note = (to < from).then_some(BACKWARDS);
    let start = from.min(to).to_zoned_datetime(local.clone());
    let end = from.max(to).to_zoned_datetime(local.clone());
    Ok(Answer::Ready(Difference {
        note,
        outputs: difference_outputs(&start, &end)?,
    }))
}

fn difference_outputs(
    start: &ZonedDateTime,
    end: &ZonedDateTime,
) -> Result<Vec<Output>, TimeError> {
    let span = start
        .until((Unit::Year, end))
        .map_err(|_| TimeError::OutOfRange)?;
    let parts = [
        (i64::from(span.get_years()), "year"),
        (i64::from(span.get_months()), "month"),
        (i64::from(span.get_days()), "day"),
        (i64::from(span.get_hours()), "hour"),
        (span.get_minutes(), "minute"),
        (span.get_seconds(), "second"),
    ];
    let mut calendar: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n != 0)
        .map(|(n, unit)| counted(*n, unit))
        .collect();
    if calendar.is_empty() {
        calendar.push("0 minutes".to_owned());
    }
    let days = start
        .date()
        .until((Unit::Day, end.date()))
        .map_err(|_| TimeError::OutOfRange)?
        .get_days();
    let days = i64::from(days);
    let seconds = end.timestamp().as_second() - start.timestamp().as_second();
    let total = |length: i64| {
        let value = format!("{:.6}", seconds as f64 / length as f64);
        value.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    Ok(vec![
        output("Calendar difference", calendar.join(", ")),
        output("Calendar days", counted(days, "day")),
        output(
            "Weeks and days",
            format!(
                "{}, {}",
                counted(days / 7, "week"),
                counted(days % 7, "day")
            ),
        ),
        output("Total hours", total(3600)),
        output("Total minutes", total(60)),
        output("Total seconds", seconds.to_string()),
    ])
}

struct Amount {
    years: i64,
    months: i64,
    weeks: i64,
    days: i64,
    seconds: i64,
}

fn read_amount(text: &str) -> Result<Amount, TimeError> {
    let mut amount = Amount {
        years: 0,
        months: 0,
        weeks: 0,
        days: 0,
        seconds: 0,
    };
    for (number, unit) in parse::amounts(text).ok_or(TimeError::Amount)? {
        if !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(TimeError::Amount);
        }
        let number: i64 = number.parse().map_err(|_| TimeError::OutOfRange)?;
        let (slot, size) = match unit.as_str() {
            "y" => (&mut amount.years, 1),
            "mo" => (&mut amount.months, 1),
            "w" => (&mut amount.weeks, 1),
            "d" => (&mut amount.days, 1),
            "h" => (&mut amount.seconds, 3600),
            "m" | "min" => (&mut amount.seconds, 60),
            "s" => (&mut amount.seconds, 1),
            _ => return Err(TimeError::Amount),
        };
        *slot = number
            .checked_mul(size)
            .and_then(|n| n.checked_add(*slot))
            .ok_or(TimeError::OutOfRange)?;
    }
    Ok(amount)
}

/// Forward out of a gap, the earlier of a repeated time; says so in `notes`.
fn settle(
    typed: DateTime,
    local: &TimeZone,
    notes: &mut Vec<&'static str>,
) -> Result<Timestamp, TimeError> {
    let (instant, note) = match clock::resolve(typed, local)? {
        Local::One(instant) => return Ok(instant),
        // The later reading of a skipped time is the one after the jump.
        Local::Gap([_, later]) => (later, SKIPPED),
        Local::Fold([earlier, _]) => (earlier, REPEATED),
    };
    if !notes.contains(&note) {
        notes.push(note);
    }
    Ok(instant)
}

/// Applies `amount` (such as `1y 2mo 3w 4d 5h 6m 7s`) to a local start.
///
/// Years and months go first, then weeks and days on the calendar, then the time as elapsed.
pub fn add_subtract(
    start: &str,
    operation: Operation,
    amount: &str,
    local: &TimeZone,
) -> Result<Added, TimeError> {
    let start = parse::local_field(start)?;
    let amount = read_amount(amount)?;
    let sign = match operation {
        Operation::Add => 1,
        Operation::Subtract => -1,
    };
    let range = |_| TimeError::OutOfRange;
    let mut notes = Vec::new();
    let months = Span::new()
        .try_years(sign * amount.years)
        .and_then(|s| s.try_months(sign * amount.months))
        .map_err(range)?;
    let days = Span::new()
        .try_weeks(sign * amount.weeks)
        .and_then(|s| s.try_days(sign * amount.days))
        .map_err(range)?;
    let on_calendar =
        amount.years != 0 || amount.months != 0 || amount.weeks != 0 || amount.days != 0;
    // Only the local time the result rests on is settled, so a note never names another one.
    let typed = if on_calendar {
        let moved = start.date().checked_add(months).map_err(range)?;
        if (amount.years != 0 || amount.months != 0) && moved.day() != start.day() {
            notes.push(MONTH_END);
        }
        let moved = moved.checked_add(days).map_err(range)?;
        moved.to_datetime(start.time())
    } else {
        start
    };
    let instant = settle(typed, local, &mut notes)?;
    let seconds = sign
        .checked_mul(amount.seconds)
        .ok_or(TimeError::OutOfRange)?;
    let instant = instant
        .checked_add(SignedDuration::from_secs(seconds))
        .map_err(range)?;

    let zoned = instant.to_zoned_datetime(local.clone());
    let mut shown = format!(
        "{} {}",
        clock::iso_date(zoned.date()),
        clock::hour_minute(zoned.datetime())
    );
    if zoned.second() != 0 {
        shown = format!("{shown}:{:02}", zoned.second());
    }
    let outputs = vec![
        output("Local", shown),
        output("Weekday", clock::weekday_name(zoned.weekday())),
        output("ISO 8601", iso_local(&zoned)),
        output("ISO 8601 UTC", instant.to_string()),
        output("Unix seconds", instant.as_second().to_string()),
    ];
    Ok(Added { notes, outputs })
}
