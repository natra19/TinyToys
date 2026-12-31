//! How the user's locale writes numbers.

use tt_core::units::Separators;
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_SDECIMAL, LOCALE_STHOUSAND};
use windows::core::PCWSTR;

/// Room for either separator and its terminator, with margin.
const BUFFER: usize = 16;

/// The decimal and group separators of the current user's locale, the user's own changes in
/// Region settings included. Read on every call. `.` and `,` stand in for what cannot be read.
pub fn separators() -> Separators {
    from_text(read(LOCALE_SDECIMAL), read(LOCALE_STHOUSAND))
}

fn read(kind: u32) -> Option<String> {
    let mut buffer = [0u16; BUFFER];
    // SAFETY: a null name is LOCALE_NAME_USER_DEFAULT; the buffer is passed with its length.
    let written = unsafe { GetLocaleInfoEx(PCWSTR::null(), kind, Some(&mut buffer)) };
    // The count includes the terminator; 0 is failure.
    let length = usize::try_from(written).ok()?.checked_sub(1)?;
    String::from_utf16(buffer.get(..length)?).ok()
}

/// Only single characters that cannot be part of a number are usable.
fn separator(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let first = chars.next()?;
    let usable = chars.next().is_none() && !first.is_ascii_alphanumeric() && first != '-';
    usable.then_some(first)
}

fn from_text(decimal: Option<String>, group: Option<String>) -> Separators {
    let fallback = Separators::default();
    let decimal = decimal
        .as_deref()
        .and_then(separator)
        .unwrap_or(fallback.decimal);
    // An empty group separator means no grouping; an unreadable one falls back.
    let group = match group {
        Some(text) => separator(&text),
        None => fallback.group,
    };
    Separators {
        decimal,
        group: group.filter(|group| *group != decimal),
    }
}

#[cfg(test)]
mod tests;
