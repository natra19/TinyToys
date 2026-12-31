//! The bundled time zone database, typed local times, and how dates and offsets are written.

use jiff::civil::{Date, DateTime, Weekday};
use jiff::tz::{AmbiguousOffset, Offset, TimeZone, TimeZoneDatabase};
use jiff::{Timestamp, ZonedDateTime};
use std::sync::LazyLock;

use crate::cities;
use crate::error::TimeError;

#[cfg(test)]
mod tests;

/// The bundled database only, so that the shown version is the one in use.
static DB: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

/// Version of the bundled IANA time zone database, for the tool page and About.
pub fn tzdb_version() -> &'static str {
    jiff_tzdb::VERSION
}

/// The zone with this IANA id (or `UTC`), if the bundled database knows it.
pub fn zone(id: &str) -> Option<TimeZone> {
    DB.get(id).ok()
}

/// The Windows time zone as `jiff` maps it, from the bundled database; UTC if it cannot be told.
pub fn system_zone() -> TimeZone {
    TimeZone::try_system()
        .ok()
        .and_then(|system| zone(system.iana_name()?))
        .unwrap_or(TimeZone::UTC)
}

/// Which of the two readings of a skipped or repeated local time the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Earlier,
    Later,
}

/// One button of a [`Choice`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChoiceOption {
    pub label: String,
    pub pick: Pick,
    pub instant: Timestamp,
}

/// A typed local time that does not exist or happens twice. Nothing changes until answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    /// Banner text.
    pub message: String,
    /// Which input asked: 0, except `To` of a difference, which is 1.
    pub field: usize,
    /// The earlier instant first.
    pub options: [ChoiceOption; 2],
}

/// A result, or the question that has to be answered first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer<T> {
    Ready(T),
    Choose(Choice),
}

pub(crate) enum Local {
    One(Timestamp),
    /// `[earlier, later]` instants.
    Gap([Timestamp; 2]),
    Fold([Timestamp; 2]),
}

pub(crate) fn resolve(local: DateTime, tz: &TimeZone) -> Result<Local, TimeError> {
    let at = |offset: Offset| {
        offset
            .to_timestamp(local)
            .map_err(|_| TimeError::OutOfRange)
    };
    let pair = |a: Timestamp, b: Timestamp| [a.min(b), a.max(b)];
    Ok(match tz.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } => Local::One(at(offset)?),
        AmbiguousOffset::Gap { before, after } => Local::Gap(pair(at(before)?, at(after)?)),
        AmbiguousOffset::Fold { before, after } => Local::Fold(pair(at(before)?, at(after)?)),
    })
}

/// A typed local time: the instant, the chosen one, or the question. `place` names the zone.
pub(crate) fn typed(
    local: DateTime,
    tz: &TimeZone,
    place: &str,
    pick: Option<Pick>,
) -> Result<Answer<Timestamp>, TimeError> {
    let (instants, gap) = match resolve(local, tz)? {
        Local::One(instant) => return Ok(Answer::Ready(instant)),
        Local::Gap(instants) => (instants, true),
        Local::Fold(instants) => (instants, false),
    };
    if let Some(pick) = pick {
        return Ok(Answer::Ready(instants[pick as usize]));
    }
    let date_of = |instant: Timestamp| instant.to_zoned_datetime(tz.clone()).date();
    // Around a skipped day or midnight the two buttons differ by their date.
    let dated = date_of(instants[0]) != date_of(instants[1]);
    let option = |pick: Pick| {
        let instant = instants[pick as usize];
        let zoned = instant.to_zoned_datetime(tz.clone());
        let offset = utc_offset(zoned.offset());
        let label = match (gap, pick) {
            (true, _) => {
                let mut wall = hour_minute(zoned.datetime());
                if dated {
                    wall = format!("{} {wall}", iso_date(zoned.date()));
                }
                format!("Use {wall} ({offset})")
            }
            (false, Pick::Earlier) => format!("Earlier ({offset})"),
            (false, Pick::Later) => format!("Later ({offset})"),
        };
        ChoiceOption {
            label,
            pick,
            instant,
        }
    };
    let time = hour_minute(local);
    let date = iso_date(local.date());
    let message = if gap {
        format!("{time} on {date} does not exist in {place}: the clocks skip it. Choose one.")
    } else {
        format!("{time} on {date} happens twice in {place}. Choose one.")
    };
    Ok(Answer::Choose(Choice {
        message,
        field: 0,
        options: [option(Pick::Earlier), option(Pick::Later)],
    }))
}

/// The city a zone is called after in messages: its largest one, else the id's last part.
pub(crate) fn zone_name(tz: &TimeZone) -> String {
    let id = tz.iana_name().unwrap_or("UTC");
    match cities::largest_in(id) {
        Some(city) => city.name.to_owned(),
        None => id.rsplit('/').next().unwrap_or(id).replace('_', " "),
    }
}

/// `UTC+07:00`, with a minus sign (U+2212) west of Greenwich.
pub(crate) fn utc_offset(offset: Offset) -> String {
    let seconds = offset.seconds();
    let sign = if seconds < 0 { '−' } else { '+' };
    let minutes = seconds.unsigned_abs() / 60;
    format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Four digits, after the sign for years before 0.
pub(crate) fn iso_year(year: i16) -> String {
    let sign = if year < 0 { "-" } else { "" };
    format!("{sign}{:04}", year.unsigned_abs())
}

pub(crate) fn iso_date(date: Date) -> String {
    format!(
        "{}-{:02}-{:02}",
        iso_year(date.year()),
        date.month(),
        date.day()
    )
}

pub(crate) fn hour_minute(local: DateTime) -> String {
    format!("{:02}:{:02}", local.hour(), local.minute())
}

pub(crate) fn weekday_name(day: Weekday) -> &'static str {
    const NAMES: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    NAMES[day.to_monday_zero_offset() as usize]
}

/// `Mon`, `Tue`...
pub(crate) fn short_weekday(day: Weekday) -> &'static str {
    &weekday_name(day)[..3]
}

/// `Jan`, `Feb`... for a month 1 to 12.
pub(crate) fn short_month(month: i8) -> &'static str {
    const NAMES: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    NAMES
        .get(usize::from(month.unsigned_abs()).wrapping_sub(1))
        .copied()
        .unwrap_or("")
}

/// `Sun 2027-03-14`.
pub(crate) fn day_label(zoned: &ZonedDateTime) -> String {
    format!(
        "{} {}",
        short_weekday(zoned.weekday()),
        iso_date(zoned.date())
    )
}
