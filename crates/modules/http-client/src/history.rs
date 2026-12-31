//! The History view: what is listed, the filter, and an entry opened again. Writing goes
//! through `tt-http`, which masks secrets itself.

#[cfg(test)]
mod tests;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_http::store::local::HistoryEntry;

use crate::request::{Draft, edit};
use crate::response::{size_text, time_text};

pub(crate) struct Line {
    pub(crate) id: u64,
    pub(crate) when: String,
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) status: String,
    pub(crate) time: String,
    pub(crate) size: String,
}

/// `14:05` today, else `2026-12-29 14:05`, in local time.
pub(crate) fn when_text(when_ms: i64, now_ms: i64, zone: &TimeZone) -> String {
    let at = |ms| {
        Timestamp::from_millisecond(ms)
            .unwrap_or(Timestamp::UNIX_EPOCH)
            .to_zoned_datetime(zone.clone())
    };
    let (when, now) = (at(when_ms), at(now_ms));
    if when.date() == now.date() {
        when.strftime("%H:%M").to_string()
    } else {
        when.strftime("%Y-%m-%d %H:%M").to_string()
    }
}

/// Newest first, those whose method, URL or status hold `filter`.
pub(crate) fn lines(entries: &[HistoryEntry], filter: &str, now_ms: i64) -> Vec<Line> {
    let zone = TimeZone::system();
    let wanted = filter.trim().to_lowercase();
    entries
        .iter()
        .rev()
        .filter_map(|entry| {
            let status = entry
                .status
                .map_or_else(|| "No response".to_owned(), |s| s.to_string());
            let found = wanted.is_empty()
                || entry.url.to_lowercase().contains(&wanted)
                || entry.method.to_lowercase().contains(&wanted)
                || status.to_lowercase().contains(&wanted);
            found.then(|| Line {
                id: entry.id,
                when: when_text(entry.when_ms, now_ms, &zone),
                method: entry.method.clone(),
                url: entry.url.clone(),
                status,
                time: time_text(std::time::Duration::from_millis(entry.duration_ms)),
                size: size_text(entry.size),
            })
        })
        .collect()
}

/// An entry as a new unsaved request; `None` if it cannot be read.
pub(crate) fn open(entry: &HistoryEntry) -> Option<Draft> {
    let mut draft = Draft {
        request: entry.request().ok()?,
        unsaved: true,
        ..Draft::default()
    };
    edit::clear_masked(&mut draft);
    Some(draft)
}
