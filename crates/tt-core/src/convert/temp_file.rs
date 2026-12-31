//! Names and lifetime of the temporary files used by the file formats.

use std::time::{Duration, SystemTime};

#[cfg(test)]
mod tests;

const MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

/// Kind of temporary file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Text,
    Html,
    Png,
}

impl FileKind {
    pub fn extension(self) -> &'static str {
        match self {
            FileKind::Text => "txt",
            FileKind::Html => "html",
            FileKind::Png => "png",
        }
    }
}

/// A local date and time supplied by the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// `TinyToys_<date>_<time>.<ext>`, for example `TinyToys_2026-12-26_030509.txt`.
pub fn temp_file_name(kind: FileKind, time: LocalTime) -> String {
    let LocalTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    } = time;
    format!(
        "TinyToys_{year:04}-{month:02}-{day:02}_{hour:02}{minute:02}{second:02}.{}",
        kind.extension()
    )
}

/// Whether a file last modified at `modified` is older than 24 hours. A time in the future is
/// not expired.
pub fn is_expired(modified: SystemTime, now: SystemTime) -> bool {
    now.duration_since(modified).is_ok_and(|age| age > MAX_AGE)
}
