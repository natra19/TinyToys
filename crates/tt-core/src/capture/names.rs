//! Names of screenshot and recording files, safe for Windows.
//!
//! `Screenshot 2026-12-29 14-20-05.png`, then ` (2)`. Whether a name is taken is asked of the
//! caller; the file itself must still be created without replacing, and the next name tried if
//! that fails.

use unicode_segmentation::UnicodeSegmentation;

/// Longest window title kept in a name, in UTF-16 units. It leaves room for the folder within the
/// 260 units of a classic path.
const MAX_TITLE_UNITS: usize = 80;
/// Names tried before giving up.
const MAX_NUMBER: u32 = 9999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileKind {
    Screenshot,
    Recording,
}

/// Local date and time of the capture, read by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// The name of a new file; `extension` without the dot. A title, when given, follows the time.
pub fn file_name(kind: FileKind, at: Stamp, title: Option<&str>, extension: &str) -> String {
    let prefix = match kind {
        FileKind::Screenshot => "Screenshot",
        FileKind::Recording => "Recording",
    };
    let Stamp {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = at;
    let mut name =
        format!("{prefix} {year:04}-{month:02}-{day:02} {hour:02}-{minute:02}-{second:02}");
    if let Some(title) = title.and_then(|t| safe_part(t, MAX_TITLE_UNITS)) {
        name.push(' ');
        name.push_str(&title);
    }
    name.push('.');
    name.push_str(extension);
    name
}

/// `stem (word).extension`, for `(recovered)` and `(trimmed)`.
pub fn with_note(name: &str, note: &str) -> String {
    let (stem, dot_extension) = split(name);
    format!("{stem} ({note}){dot_extension}")
}

/// `name`, else `name (2)` and so on: the first one `taken` says no to. `None` after
/// [`MAX_NUMBER`] tries.
pub fn free_name(name: &str, mut taken: impl FnMut(&str) -> bool) -> Option<String> {
    if !taken(name) {
        return Some(name.to_owned());
    }
    (2..=MAX_NUMBER)
        .map(|n| with_note(name, &n.to_string()))
        .find(|candidate| !taken(candidate))
}

/// The name before its extension, and the extension with its dot.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => name.split_at(dot),
        _ => (name, ""),
    }
}

/// Characters that change how a name reads without being seen: controls, direction marks and
/// overrides, zero-width space, word joiner and the byte order mark. Joiners stay: emoji and some
/// scripts need them.
fn is_hidden(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{061C}' | '\u{200B}' | '\u{200E}' | '\u{200F}' | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// Text that can be part of a file name: no separators, reserved or hidden characters, no dots or
/// spaces at either end, at most `max_units` UTF-16 units, never a device name. `None` when
/// nothing is left.
pub fn safe_part(text: &str, max_units: usize) -> Option<String> {
    let replaced: String = text
        .chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if is_hidden(c) => None,
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => Some(' '),
            c => Some(c),
        })
        .collect();
    let spaced = replaced.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut units = 0;
    let cut: String = spaced
        .graphemes(true)
        .take_while(|g| {
            units += g.encode_utf16().count();
            units <= max_units
        })
        .collect();
    let trimmed = cut.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() {
        return None;
    }
    Some(if is_device(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_owned()
    })
}

/// Windows opens a device for these names, also with an extension after them.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    let upper = stem.to_ascii_uppercase();
    if ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"].contains(&upper.as_str()) {
        return true;
    }
    let number = upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"));
    number.is_some_and(|n| {
        let mut digits = n.chars();
        matches!(digits.next(), Some('0'..='9' | '¹' | '²' | '³')) && digits.next().is_none()
    })
}

#[cfg(test)]
mod tests;
