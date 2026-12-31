//! Numbers as the user's locale writes them.

/// The longest number read, in bytes. Longer text is not a number someone typed.
const LONGEST: usize = 64;
/// Significant digits of a result.
const SHOWN_DIGITS: usize = 10;
/// Decimal exponents outside this range are written in scientific form.
const PLAIN_EXPONENTS: std::ops::Range<i32> = -7..15;
/// Group separators that stand for each other: what a keyboard types and what a locale uses.
const SPACES: [char; 3] = [' ', '\u{a0}', '\u{202f}'];
const APOSTROPHES: [char; 2] = ['\'', '’'];

/// The decimal and group separators of a locale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Separators {
    pub decimal: char,
    /// `None` for a locale that does not group digits.
    pub group: Option<char>,
}

impl Default for Separators {
    fn default() -> Self {
        Self {
            decimal: '.',
            group: Some(','),
        }
    }
}

impl Separators {
    fn is_group(self, c: char) -> bool {
        let Some(group) = self.group else {
            return false;
        };
        let families: [&[char]; 2] = [&SPACES, &APOSTROPHES];
        match families.iter().find(|family| family.contains(&group)) {
            Some(family) => family.contains(&c),
            None => c == group,
        }
    }

    pub(super) fn groups_with_apostrophe(self) -> bool {
        self.group.is_some_and(|group| APOSTROPHES.contains(&group))
    }

    fn is_mark(self, c: char) -> bool {
        c == '.' || c == ',' || c == self.decimal
    }
}

fn digits_at(text: &str) -> usize {
    text.bytes().take_while(u8::is_ascii_digit).count()
}

/// How many bytes at the start of `text` belong to a number; 0 if none starts there. The result
/// may still be malformed (`1.2.3`): [`parse_number`] decides.
pub(super) fn number_length(text: &str, separators: Separators) -> usize {
    let mut chars = text.chars();
    let mut end = match chars.next() {
        Some(sign @ ('+' | '-' | '−')) => sign.len_utf8(),
        _ => 0,
    };
    let rest = &text[end..];
    let leading_mark = rest
        .chars()
        .next()
        .is_some_and(|c| separators.is_mark(c) && digits_at(&rest[c.len_utf8()..]) > 0);
    if digits_at(rest) == 0 && !leading_mark {
        return 0;
    }
    end += digits_at(rest);
    while let Some(c) = text[end..].chars().next() {
        let after = end + c.len_utf8();
        let digits = digits_at(&text[after..]);
        if !(separators.is_mark(c) || (separators.is_group(c) && digits == 3)) {
            break;
        }
        end = after + digits;
    }
    end + exponent_length(&text[end..])
}

fn exponent_length(text: &str) -> usize {
    let Some(rest) = text.strip_prefix(['e', 'E']) else {
        return 0;
    };
    let sign = usize::from(rest.starts_with(['+', '-']));
    match digits_at(&rest[sign..]) {
        0 => 0,
        digits => 1 + sign + digits,
    }
}

/// Reads a whole number text by the spec's rules: well-formed groups of three with the locale
/// group separator, else a single `.` or `,` as the decimal mark. `None` for anything else. The
/// value may be infinite (`1e999`); callers report that as out of range.
pub fn parse_number(text: &str, separators: Separators) -> Option<f64> {
    let text = text.trim();
    if text.is_empty() || text.len() > LONGEST || number_length(text, separators) != text.len() {
        return None;
    }
    let (negative, unsigned) = match text.strip_prefix(['-', '−']) {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
        Some(at) => unsigned.split_at(at),
        None => (unsigned, ""),
    };
    let mantissa = ungrouped(mantissa, separators).or_else(|| single_mark(mantissa, separators))?;
    let value: f64 = format!("{mantissa}{exponent}").parse().ok()?;
    Some(if negative { -value } else { value })
}

/// Rule 1: `1,234,567.5` with the locale's own separators.
fn ungrouped(mantissa: &str, separators: Separators) -> Option<String> {
    let (whole, fraction) = match mantissa.split_once(separators.decimal) {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let groups: Vec<&str> = whole.split(|c| separators.is_group(c)).collect();
    let all_digits = |part: &str| part.bytes().all(|byte| byte.is_ascii_digit());
    let (first, rest) = groups.split_first()?;
    let well_formed = !rest.is_empty()
        && (1..=3).contains(&first.len())
        && !first.starts_with('0')
        && rest.iter().all(|group| group.len() == 3)
        && groups.iter().all(|group| all_digits(group))
        && fraction.is_none_or(all_digits);
    well_formed.then(|| format!("{}.{}", groups.concat(), fraction.unwrap_or("")))
}

/// Rule 2: at most one mark and no grouping.
fn single_mark(mantissa: &str, separators: Separators) -> Option<String> {
    let plain = mantissa.replacen(|c| separators.is_mark(c), ".", 1);
    plain
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.')
        .then_some(plain)
        .filter(|plain| plain.matches('.').count() <= 1)
}

/// A finite value written by the locale.
pub(super) struct Written {
    pub text: String,
    /// Rounding changed the value by more than 1 part in 10¹².
    pub approximate: bool,
}

/// At most 10 significant digits, no trailing zeros.
pub(super) fn write_rounded(value: f64, separators: Separators, grouped: bool) -> Written {
    let scientific = format!("{:.*e}", SHOWN_DIGITS - 1, value);
    let rounded: f64 = scientific.parse().unwrap_or(value);
    Written {
        text: write(&scientific, separators, grouped),
        approximate: (rounded - value).abs() > 1e-12 * value.abs(),
    }
}

/// Every digit that identifies the value, grouped: how "Read as" shows what was understood.
pub fn format_exact(value: f64, separators: Separators) -> String {
    write(&format!("{value:e}"), separators, true)
}

/// Drops the last-bit noise of arithmetic, keeping 15 significant digits. For computed values
/// only: a typed number is kept as it is.
pub fn without_noise(value: f64) -> f64 {
    format!("{value:.14e}").parse().unwrap_or(value)
}

/// A value as a field or a result shows it: rounded to 10 significant digits and grouped.
pub fn format_value(value: f64, separators: Separators) -> String {
    write_rounded(value, separators, true).text
}

/// Lays out Rust's `-d.ddde-7` form by the locale.
fn write(scientific: &str, separators: Separators, grouped: bool) -> String {
    let Some((mantissa, exponent)) = scientific.split_once('e') else {
        return scientific.to_owned();
    };
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let digits = digits.trim_end_matches('0');
    if digits.is_empty() {
        return "0".to_owned();
    }
    let sign = if mantissa.starts_with('-') { "-" } else { "" };
    if !PLAIN_EXPONENTS.contains(&exponent) {
        let (first, rest) = digits.split_at(1);
        let mark = if rest.is_empty() {
            String::new()
        } else {
            separators.decimal.to_string()
        };
        return format!("{sign}{first}{mark}{rest}e{exponent}");
    }
    let (whole, fraction) = match usize::try_from(exponent) {
        Ok(exponent) => {
            let length = exponent + 1;
            let split = length.min(digits.len());
            let zeros = "0".repeat(length - split);
            (
                format!("{}{zeros}", &digits[..split]),
                digits[split..].to_owned(),
            )
        }
        Err(_) => {
            let zeros = "0".repeat(exponent.unsigned_abs() as usize - 1);
            ("0".to_owned(), format!("{zeros}{digits}"))
        }
    };
    let mut text = sign.to_owned();
    for (index, digit) in whole.chars().enumerate() {
        if let Some(group) = separators.group.filter(|_| grouped)
            && index > 0
            && (whole.len() - index) % 3 == 0
        {
            text.push(group);
        }
        text.push(digit);
    }
    if !fraction.is_empty() {
        text.push(separators.decimal);
        text.push_str(&fraction);
    }
    text
}
