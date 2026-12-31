//! Timestamp and date: what one typed moment is in every notation.

use jiff::fmt::rfc2822;
use jiff::tz::{Offset as TzOffset, TimeZone};
use jiff::{Timestamp, ZonedDateTime};

use super::parse::{self, Failure, MAX_INPUT_CHARS, Offset, Stamp};
use super::{Output, counted, output};
use crate::clock::{self, Answer, Pick};
use crate::error::TimeError;

/// How a bare number is read. `Auto` goes by the digit count of its integer part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NumberUnit {
    #[default]
    Auto,
    Seconds,
    Millis,
    Micros,
    Nanos,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstantReading {
    pub instant: Timestamp,
    /// The unit or zone the input was read with.
    pub read_as: String,
    pub outputs: Vec<Output>,
}

const MAX_DIGITS: usize = 19;

/// Reads a Unix time, `now`, a local date or an RFC 3339 / ISO 8601 text.
///
/// `unit` only matters for numbers; `pick` answers an earlier [`Answer::Choose`].
pub fn read_instant(
    input: &str,
    unit: NumberUnit,
    pick: Option<Pick>,
    now: Timestamp,
    local: &TimeZone,
) -> Result<Answer<InstantReading>, TimeError> {
    let input = input.trim();
    if input.len() > MAX_INPUT_CHARS {
        return Err(TimeError::Unreadable);
    }
    let (answer, read_as) = if input.eq_ignore_ascii_case("now") {
        (Answer::Ready(now), "now".to_owned())
    } else if let Some(number) = Number::split(input) {
        let (instant, name) = number.instant(unit)?;
        (Answer::Ready(instant), format!("Unix {name}"))
    } else {
        date_text(input, pick, local)?
    };
    Ok(match answer {
        Answer::Choose(choice) => Answer::Choose(choice),
        Answer::Ready(instant) => Answer::Ready(InstantReading {
            instant,
            read_as,
            outputs: instant_outputs(instant, local, now),
        }),
    })
}

struct Number<'a> {
    negative: bool,
    whole: &'a str,
    fraction: Option<&'a str>,
}

impl<'a> Number<'a> {
    fn split(input: &'a str) -> Option<Self> {
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        let negative = input.starts_with('-') || input.starts_with('−');
        let unsigned = input.strip_prefix(['-', '−', '+']).unwrap_or(input);
        let (whole, fraction) = match unsigned.split_once('.') {
            Some((whole, fraction)) => (whole, Some(fraction)),
            None => (unsigned, None),
        };
        (digits(whole) && fraction.is_none_or(digits)).then_some(Self {
            negative,
            whole,
            fraction,
        })
    }

    fn instant(&self, unit: NumberUnit) -> Result<(Timestamp, &'static str), TimeError> {
        if self.whole.len() > MAX_DIGITS {
            return Err(TimeError::TooManyDigits);
        }
        let unit = match unit {
            NumberUnit::Auto => match self.whole.len() {
                0..=11 => NumberUnit::Seconds,
                12..=14 => NumberUnit::Millis,
                15..=17 => NumberUnit::Micros,
                _ => NumberUnit::Nanos,
            },
            chosen => chosen,
        };
        let (scale, name) = match unit {
            NumberUnit::Auto | NumberUnit::Seconds => (1_000_000_000, "seconds"),
            NumberUnit::Millis => (1_000_000, "milliseconds"),
            NumberUnit::Micros => (1_000, "microseconds"),
            NumberUnit::Nanos => (1, "nanoseconds"),
        };
        if self.fraction.is_some() && unit != NumberUnit::Seconds {
            return Err(TimeError::FractionNotAllowed);
        }
        let whole: i128 = self.whole.parse().map_err(|_| TimeError::TooManyDigits)?;
        // Digits past the nanosecond are dropped.
        let fraction: i128 = self
            .fraction
            .map(|f| format!("{f:0<9.9}").parse().unwrap_or(0))
            .unwrap_or(0);
        let nanos = whole * scale + fraction;
        let nanos = if self.negative { -nanos } else { nanos };
        let instant = Timestamp::from_nanosecond(nanos).map_err(|_| TimeError::OutOfRange)?;
        Ok((instant, name))
    }
}

fn date_text(
    input: &str,
    pick: Option<Pick>,
    local: &TimeZone,
) -> Result<(Answer<Timestamp>, String), TimeError> {
    let stamp = parse::stamp(input).map_err(|failure| match failure {
        Failure::Shape => TimeError::Unreadable,
        Failure::Invalid(error) => error,
    })?;
    let Stamp {
        local: typed,
        offset,
        zone,
    } = stamp;
    let named = zone
        .map(|id| clock::zone(id).ok_or_else(|| TimeError::UnknownZone(id.to_owned())))
        .transpose()?;
    let at = |seconds: i32| {
        TzOffset::from_seconds(seconds)
            .map_err(|_| TimeError::NoSuchDateTime)?
            .to_timestamp(typed)
            .map_err(|_| TimeError::OutOfRange)
    };
    let zone_id = |tz: &TimeZone| tz.iana_name().unwrap_or("UTC").to_owned();
    Ok(match (offset, named) {
        (Some(Offset::Zulu), _) => (Answer::Ready(at(0)?), "UTC".to_owned()),
        (Some(Offset::Seconds(seconds)), named) => {
            let instant = at(seconds)?;
            let offset = TzOffset::from_seconds(seconds).map_err(|_| TimeError::NoSuchDateTime)?;
            if let Some(tz) = &named
                && tz.to_offset(instant) != offset
            {
                return Err(TimeError::OffsetMismatch(zone_id(tz)));
            }
            let read_as = format!("offset {}", clock::utc_offset(offset));
            (Answer::Ready(instant), read_as)
        }
        (None, named) => {
            let tz = named.as_ref().unwrap_or(local);
            let answer = clock::typed(typed, tz, &clock::zone_name(tz), pick)?;
            let read_as = match named {
                Some(_) => format!("time in {}", zone_id(tz)),
                None => format!("local time ({})", zone_id(tz)),
            };
            (answer, read_as)
        }
    })
}

/// The result list for an instant, in the spec's order.
pub fn instant_outputs(instant: Timestamp, local: &TimeZone, now: Timestamp) -> Vec<Output> {
    let zoned = instant.to_zoned_datetime(local.clone());
    let utc = instant.to_zoned_datetime(TimeZone::UTC);
    let week = zoned.date().iso_week_date();
    let nanos = instant.as_nanosecond();
    let rfc = rfc2822::to_string(&zoned)
        .unwrap_or_else(|_| "Not available: RFC 2822 has no such year.".to_owned());
    vec![
        output("Local", plain(&zoned, true)),
        output("UTC", plain(&utc, false)),
        output("ISO 8601", iso_local(&zoned)),
        output("ISO 8601 UTC", instant.to_string()),
        output("RFC 2822", rfc),
        output("Relative", relative(instant, now)),
        output("Weekday", clock::weekday_name(zoned.weekday())),
        output(
            "ISO week",
            format!("{}-W{:02}", clock::iso_year(week.year()), week.week()),
        ),
        output("Day of year", zoned.date().day_of_year().to_string()),
        output("Unix seconds", nanos.div_euclid(1_000_000_000).to_string()),
        output("Unix milliseconds", nanos.div_euclid(1_000_000).to_string()),
        output("Unix microseconds", nanos.div_euclid(1_000).to_string()),
        output("Unix nanoseconds", nanos.to_string()),
    ]
}

fn plain(zoned: &ZonedDateTime, with_offset: bool) -> String {
    let time = zoned.time();
    let mut text = format!(
        "{} {:02}:{:02}:{:02}",
        clock::iso_date(zoned.date()),
        time.hour(),
        time.minute(),
        time.second()
    );
    if with_offset {
        text = format!("{text} {}", clock::utc_offset(zoned.offset()));
    }
    text
}

pub(super) fn iso_local(zoned: &ZonedDateTime) -> String {
    zoned
        .timestamp()
        .display_with_offset(zoned.offset())
        .to_string()
}

/// `just now`, `5 minutes ago`, `in 2 years`. Refresh it each minute.
pub fn relative(instant: Timestamp, now: Timestamp) -> String {
    const HOUR: f64 = 3600.0;
    const DAY: f64 = 86_400.0;
    const MONTH: f64 = 30.4375 * DAY;
    const YEAR: f64 = 365.25 * DAY;
    let delta = instant.as_second() - now.as_second();
    let size = delta.unsigned_abs() as f64;
    if size < 45.0 {
        return "just now".to_owned();
    }
    let (unit, length) = if size < 45.0 * 60.0 {
        ("minute", 60.0)
    } else if size < 22.0 * HOUR {
        ("hour", HOUR)
    } else if size < 26.0 * DAY {
        ("day", DAY)
    } else if size < 11.0 * MONTH {
        ("month", MONTH)
    } else {
        ("year", YEAR)
    };
    let count = counted((size / length).round().max(1.0) as i64, unit);
    if delta < 0 {
        format!("{count} ago")
    } else {
        format!("in {count}")
    }
}
