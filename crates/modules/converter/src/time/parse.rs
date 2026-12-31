//! Readers for typed dates, times, offsets and number-unit amounts. ASCII only.

use jiff::civil::{Date, DateTime, Time};

use crate::error::TimeError;

/// Longer input is never a date, a time or an amount.
pub(crate) const MAX_INPUT_CHARS: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offset {
    /// `Z`: the instant is in UTC and says nothing about the local offset.
    Zulu,
    Seconds(i32),
}

pub(crate) struct Stamp<'a> {
    pub local: DateTime,
    pub offset: Option<Offset>,
    pub zone: Option<&'a str>,
}

/// Why a stamp was not read: `Shape` means the text is not a date at all.
pub(crate) enum Failure {
    Shape,
    Invalid(TimeError),
}

struct Cursor<'a>(&'a str);

impl Cursor<'_> {
    fn eat(&mut self, any: &[char]) -> Option<char> {
        let first = self.0.chars().next()?;
        any.contains(&first).then(|| {
            self.0 = &self.0[first.len_utf8()..];
            first
        })
    }

    /// Exactly `count` digits.
    fn digits(&mut self, count: usize) -> Result<i32, Failure> {
        let head = self.0.get(..count).ok_or(Failure::Shape)?;
        if !head.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Failure::Shape);
        }
        self.0 = &self.0[count..];
        head.parse().map_err(|_| Failure::Shape)
    }

    fn run_of_digits(&mut self) -> &str {
        let end = self
            .0
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(self.0.len());
        let (head, tail) = self.0.split_at(end);
        self.0 = tail;
        head
    }

    fn expect(&mut self, c: char) -> Result<(), Failure> {
        self.eat(&[c]).map(drop).ok_or(Failure::Shape)
    }
}

/// `YYYY-MM-DD`, years also as `-YYYY` or `±YYYYYY`.
fn date(cursor: &mut Cursor) -> Result<(i32, i32, i32), Failure> {
    let sign = cursor.eat(&['+', '-']);
    let length = cursor.0.find('-').ok_or(Failure::Shape)?;
    if length != 4 && !(length == 6 && sign.is_some()) {
        return Err(Failure::Shape);
    }
    let year = cursor.digits(length)?;
    let year = if sign == Some('-') { -year } else { year };
    cursor.expect('-')?;
    let month = cursor.digits(2)?;
    cursor.expect('-')?;
    let day = cursor.digits(2)?;
    Ok((year, month, day))
}

/// `HH:MM[:SS[.fraction]]` as hour, minute, second, nanosecond.
fn time(cursor: &mut Cursor) -> Result<[i32; 4], Failure> {
    let hour = cursor.digits(2)?;
    cursor.expect(':')?;
    let minute = cursor.digits(2)?;
    let (mut second, mut nanos) = (0, 0);
    if cursor.eat(&[':']).is_some() {
        second = cursor.digits(2)?;
        if cursor.eat(&['.', ',']).is_some() {
            let fraction = cursor.run_of_digits();
            if fraction.is_empty() || fraction.len() > 9 {
                return Err(Failure::Shape);
            }
            nanos = format!("{fraction:0<9}")
                .parse()
                .map_err(|_| Failure::Shape)?;
        }
    }
    Ok([hour, minute, second, nanos])
}

fn offset(cursor: &mut Cursor) -> Result<Option<Offset>, Failure> {
    if cursor.eat(&['Z', 'z']).is_some() {
        return Ok(Some(Offset::Zulu));
    }
    let Some(sign) = cursor.eat(&['+', '-', '−']) else {
        return Ok(None);
    };
    let hours = cursor.digits(2)?;
    let colon = cursor.eat(&[':']).is_some();
    let minutes = if colon || cursor.0.starts_with(|c: char| c.is_ascii_digit()) {
        cursor.digits(2)?
    } else {
        0
    };
    let seconds = if cursor.eat(&[':']).is_some() {
        cursor.digits(2)?
    } else {
        0
    };
    if hours > 25 || minutes > 59 || seconds > 59 {
        return Err(Failure::Invalid(TimeError::NoSuchDateTime));
    }
    let total = hours * 3600 + minutes * 60 + seconds;
    Ok(Some(Offset::Seconds(if sign == '+' {
        total
    } else {
        -total
    })))
}

fn civil((year, month, day): (i32, i32, i32), t: [i32; 4]) -> Result<DateTime, Failure> {
    let invalid = || Failure::Invalid(TimeError::NoSuchDateTime);
    if !(-9999..=9999).contains(&year) {
        return Err(Failure::Invalid(TimeError::OutOfRange));
    }
    // Two digits each, so the casts cannot lose anything.
    let date = Date::new(year as i16, month as i8, day as i8).map_err(|_| invalid())?;
    let time = Time::new(t[0] as i8, t[1] as i8, t[2] as i8, t[3]).map_err(|_| invalid())?;
    Ok(date.to_datetime(time))
}

/// A date, a date and time, or RFC 3339 with an offset and optionally `[Area/City]`.
pub(crate) fn stamp(text: &str) -> Result<Stamp<'_>, Failure> {
    let mut cursor = Cursor(text);
    let day = date(&mut cursor)?;
    let mut clock = [0; 4];
    let mut zone_offset = None;
    let has_time = cursor.eat(&['T', 't', ' ']).is_some();
    if has_time {
        cursor.0 = cursor.0.trim_start();
        clock = time(&mut cursor)?;
        zone_offset = offset(&mut cursor)?;
    }
    let mut zone = None;
    let rest = cursor.0.trim_start();
    if has_time && rest.starts_with('[') {
        zone = Some(
            rest.strip_prefix('[')
                .and_then(|r| r.strip_suffix(']'))
                .ok_or(Failure::Shape)?,
        );
    } else if !rest.is_empty() {
        return Err(Failure::Shape);
    }
    Ok(Stamp {
        local: civil(day, clock)?,
        offset: zone_offset,
        zone,
    })
}

/// A date or date and time in local time, without offset or zone.
pub(crate) fn local_field(text: &str) -> Result<DateTime, TimeError> {
    let text = text.trim();
    if text.len() > MAX_INPUT_CHARS {
        return Err(TimeError::DateField);
    }
    match stamp(text) {
        Ok(Stamp {
            local,
            offset: None,
            zone: None,
        }) => Ok(local),
        Ok(_) | Err(Failure::Shape) => Err(TimeError::DateField),
        Err(Failure::Invalid(error)) => Err(error),
    }
}

/// Splits `2d 4h30m` into `("2", "d"), ("4", "h"), ("30", "m")`. Numbers may hold `.` or `,`.
/// `None` if the text is anything else; units come back in lower case.
pub(crate) fn amounts(text: &str) -> Option<Vec<(&str, String)>> {
    let mut rest = text.trim();
    if rest.is_empty() || rest.len() > MAX_INPUT_CHARS {
        return None;
    }
    let mut parts = Vec::new();
    while !rest.is_empty() {
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == ','))
            .unwrap_or(rest.len());
        let (number, tail) = rest.split_at(end);
        if !number.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        let tail = tail.trim_start();
        let end = tail
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(tail.len());
        let (unit, tail) = tail.split_at(end);
        parts.push((number, unit.to_ascii_lowercase()));
        rest = tail.trim_start();
    }
    Some(parts)
}
