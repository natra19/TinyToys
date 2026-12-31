//! Duration: one length of time in several notations.

use super::parse::{self, MAX_INPUT_CHARS};
use super::{Output, output};
use crate::error::TimeError;

const SECOND: i128 = 1_000_000_000;
const MINUTE: i128 = 60 * SECOND;
const HOUR: i128 = 60 * MINUTE;
const DAY: i128 = 24 * HOUR;
/// Far beyond the supported years, and small enough that nothing below overflows.
const LIMIT: i128 = 1_000_000_000_000_000 * SECOND;
/// Decimals kept of a typed number.
const DECIMALS: usize = 9;

/// Reads `90m`, `2d 4h 5s`, a bare number of seconds or ISO 8601 `PT1H30M`.
pub fn duration(input: &str) -> Result<Vec<Output>, TimeError> {
    let input = input.trim();
    if input.len() > MAX_INPUT_CHARS {
        return Err(TimeError::Duration);
    }
    let nanos = match input.strip_prefix(['P', 'p']) {
        Some(iso) => read_iso(iso)?,
        None => read_units(input)?,
    };
    Ok(vec![
        output("Duration", words(nanos)),
        output("Total seconds", decimal(nanos, SECOND)),
        output("Total minutes", decimal(nanos, MINUTE)),
        output("Total hours", decimal(nanos, HOUR)),
        output("Total days", decimal(nanos, DAY)),
        output("ISO 8601", iso(nanos)),
    ])
}

/// `number * unit` in nanoseconds; the number is digits with at most one `.` or `,`.
fn scaled(number: &str, unit: i128) -> Result<i128, TimeError> {
    let (whole, fraction) = number.split_once(['.', ',']).unwrap_or((number, ""));
    if whole.is_empty() || !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TimeError::Duration);
    }
    if !whole.bytes().all(|b| b.is_ascii_digit()) {
        return Err(TimeError::Duration);
    }
    let whole: i128 = whole.parse().map_err(|_| TimeError::DurationRange)?;
    let fraction: i128 = format!("{fraction:0<9.9}")
        .parse()
        .map_err(|_| TimeError::Duration)?;
    let scale = 10_i128.pow(DECIMALS as u32);
    whole
        .checked_mul(unit)
        .and_then(|n| n.checked_add(fraction * unit / scale))
        .ok_or(TimeError::DurationRange)
}

fn add(total: i128, part: i128) -> Result<i128, TimeError> {
    total
        .checked_add(part)
        .filter(|sum| *sum <= LIMIT)
        .ok_or(TimeError::DurationRange)
}

fn read_units(input: &str) -> Result<i128, TimeError> {
    let parts = parse::amounts(input).ok_or(TimeError::Duration)?;
    if let [(number, unit)] = parts.as_slice()
        && unit.is_empty()
    {
        return add(0, scaled(number, SECOND)?);
    }
    let mut total = 0;
    for (number, unit) in parts {
        let size = match unit.as_str() {
            "w" => 7 * DAY,
            "d" => DAY,
            "h" => HOUR,
            "m" | "min" => MINUTE,
            "s" => SECOND,
            "ms" => SECOND / 1000,
            "y" | "yr" | "mo" => return Err(TimeError::CalendarDuration),
            _ => return Err(TimeError::Duration),
        };
        total = add(total, scaled(number, size)?)?;
    }
    Ok(total)
}

/// The part after `P`. Designators must come in order, each at most once.
fn read_iso(text: &str) -> Result<i128, TimeError> {
    let (date, time) = match text.split_once(['T', 't']) {
        Some((date, time)) if !time.is_empty() => (date, time),
        Some(_) => return Err(TimeError::Duration),
        None => (text, ""),
    };
    if date.is_empty() && time.is_empty() {
        return Err(TimeError::Duration);
    }
    if date.contains(['Y', 'y', 'M', 'm']) {
        return Err(TimeError::CalendarDuration);
    }
    let date = read_part(date, &[('w', 7 * DAY), ('d', DAY)])?;
    let time = read_part(time, &[('h', HOUR), ('m', MINUTE), ('s', SECOND)])?;
    add(date, time)
}

fn read_part(mut text: &str, mut designators: &[(char, i128)]) -> Result<i128, TimeError> {
    let mut total = 0;
    while !text.is_empty() {
        let end = text
            .find(|c: char| c.is_ascii_alphabetic())
            .ok_or(TimeError::Duration)?;
        let designator = text[end..].chars().next().ok_or(TimeError::Duration)?;
        let index = designators
            .iter()
            .position(|(d, _)| *d == designator.to_ascii_lowercase())
            .ok_or(TimeError::Duration)?;
        total = add(total, scaled(&text[..end], designators[index].1)?)?;
        designators = &designators[index + 1..];
        text = &text[end + 1..];
    }
    Ok(total)
}

/// `1 d 3 h 46 min 40 s`, without the zero parts.
fn words(nanos: i128) -> String {
    let parts = [
        (nanos / DAY, "d"),
        (nanos % DAY / HOUR, "h"),
        (nanos % HOUR / MINUTE, "min"),
    ];
    let mut words: Vec<String> = parts
        .iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, unit)| format!("{n} {unit}"))
        .collect();
    let rest = nanos % MINUTE;
    if rest > 0 || words.is_empty() {
        words.push(format!("{} s", decimal(rest, SECOND)));
    }
    words.join(" ")
}

/// `nanos / unit` with at most 9 decimals and no trailing zeros.
fn decimal(nanos: i128, unit: i128) -> String {
    let scale = 10_i128.pow(DECIMALS as u32);
    // Rounded to the last shown decimal; LIMIT keeps the product inside i128.
    let value = (nanos * scale + unit / 2) / unit;
    let fraction = format!("{:09}", value % scale);
    let fraction = fraction.trim_end_matches('0');
    if fraction.is_empty() {
        (value / scale).to_string()
    } else {
        format!("{}.{fraction}", value / scale)
    }
}

fn iso(nanos: i128) -> String {
    let mut text = String::from("P");
    if nanos / DAY > 0 {
        text.push_str(&format!("{}D", nanos / DAY));
    }
    let (hours, minutes, rest) = (nanos % DAY / HOUR, nanos % HOUR / MINUTE, nanos % MINUTE);
    if hours > 0 || minutes > 0 || rest > 0 || nanos == 0 {
        text.push('T');
        if hours > 0 {
            text.push_str(&format!("{hours}H"));
        }
        if minutes > 0 {
            text.push_str(&format!("{minutes}M"));
        }
        if rest > 0 || nanos == 0 {
            text.push_str(&format!("{}S", decimal(rest, SECOND)));
        }
    }
    text
}
