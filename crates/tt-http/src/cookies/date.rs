//! The cookie date of RFC 6265bis 5.1.1, which accepts nearly anything.

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// Unix seconds, or `None` if it is no date.
pub(super) fn parse(text: &str) -> Option<i64> {
    let delimiter = |c: char| matches!(c, '\t' | ' '..='/' | ';'..='@' | '['..='`' | '{'..='~');
    let (mut time, mut day, mut month, mut year) = (None, None, None, None);
    for token in text.split(delimiter).filter(|token| !token.is_empty()) {
        if time.is_none() && clock(token).is_some() {
            time = clock(token);
        } else if day.is_none() && leading(token, 1, 2).is_some() {
            day = leading(token, 1, 2);
        } else if month.is_none() && month_of(token).is_some() {
            month = month_of(token);
        } else if year.is_none() {
            year = leading(token, 2, 4);
        }
    }
    let ((hour, minute, second), day, month) = (time?, day?, month?);
    let year = match year? {
        short @ 70..=99 => short + 1900,
        short @ 0..=69 => short + 2000,
        full => full,
    };
    if year < 1601 || day < 1 || day > days_in(year, month) || hour > 23 {
        return None;
    }
    if minute > 59 || second > 59 {
        return None;
    }
    let seconds = hour * 3600 + minute * 60 + second;
    Some(days_from_civil(year, month, day) * 86_400 + seconds)
}

/// `2027-01-31T12:00:00.000Z`, as browsers and their exporters write it, read as UTC.
pub(super) fn iso(text: &str) -> Option<i64> {
    let text = text.strip_suffix('Z').unwrap_or(text);
    let (date, time) = text.split_once(['T', ' ']).unwrap_or((text, "00:00:00"));
    let number = |part: Option<&str>| part?.parse::<i64>().ok();
    let mut date = date.splitn(3, '-');
    let year = number(date.next()).filter(|y| (1601..=9999).contains(y))?;
    let month = number(date.next()).filter(|m| (1..=12).contains(m))?;
    let day = number(date.next()).filter(|d| (1..=days_in(year, month)).contains(d))?;
    let mut time = time.splitn(3, ':');
    let hour = number(time.next()).filter(|h| (0..=23).contains(h))?;
    let minute = number(time.next()).filter(|m| (0..=59).contains(m))?;
    let second = match time.next() {
        Some(text) => number(text.split('.').next()).filter(|s| (0..=60).contains(s))?,
        None => 0,
    };
    let seconds = hour * 3600 + minute * 60 + second;
    Some(days_from_civil(year, month, day) * 86_400 + seconds)
}

/// A number of `least` to `most` digits at the start, not followed by another digit.
fn leading(token: &str, least: usize, most: usize) -> Option<i64> {
    let digits = token.bytes().take_while(u8::is_ascii_digit).count();
    if digits < least || digits > most {
        return None;
    }
    token[..digits].parse().ok()
}

fn clock(token: &str) -> Option<(i64, i64, i64)> {
    let mut fields = token.splitn(3, ':');
    let hour = fields.next()?;
    let minute = fields.next()?;
    let second = fields.next()?;
    let whole = |field: &str| (field.len() <= 2).then(|| leading(field, 1, 2)).flatten();
    Some((whole(hour)?, whole(minute)?, leading(second, 1, 2)?))
}

fn month_of(token: &str) -> Option<i64> {
    let start = token.get(..3)?;
    let at = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(start))?;
    i64::try_from(at + 1).ok()
}

fn days_in(year: i64, month: i64) -> i64 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        _ => 31,
    }
}

/// Days since 1970-01-01 (H. Hinnant's civil calendar algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year - era * 400;
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
    era * 146_097 + days - 719_468
}
