//! The add-place dropdown: the browse list and the filter rules of the spec.

mod rules;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::ops::Range;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_core::fold::fold;

use crate::cities::{self, CITIES, City};
use crate::clock;
use crate::zones::Place;

/// Most results of a filter; the browse list is complete.
pub const MAX_RESULTS: usize = 30;
const MAX_QUERY_CHARS: usize = 100;
const POPULAR: [(&str, &str); 10] = [
    ("London", "GB"),
    ("New York City", "US"),
    ("Los Angeles", "US"),
    ("Paris", "FR"),
    ("Dubai", "AE"),
    ("Mumbai", "IN"),
    ("Singapore", "SG"),
    ("Shanghai", "CN"),
    ("Tokyo", "JP"),
    ("Sydney", "AU"),
];

/// A text split around the part to emphasise; `matched` and `after` may be empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Emphasis {
    pub before: String,
    pub matched: String,
    pub after: String,
}

impl Emphasis {
    fn new(text: &str, range: Option<Range<usize>>) -> Self {
        let range = range.unwrap_or(text.len()..text.len());
        Self {
            before: text[..range.start].to_owned(),
            matched: text[range.clone()].to_owned(),
            after: text[range.end..].to_owned(),
        }
    }
}

/// One row of the dropdown. `name` and `zone` make the [`Place`] to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Set on the first row of a part of the browse list.
    pub heading: Option<&'static str>,
    pub name: String,
    /// Empty for `UTC`.
    pub country: String,
    pub zone: String,
    /// At the selected moment.
    pub offset: String,
    /// Current `HH:MM` there.
    pub time: String,
    /// Index in the places list, for the check mark.
    pub added: Option<usize>,
    /// `name` with the matched part set apart.
    pub name_parts: Emphasis,
    /// `country` with the matched part set apart.
    pub country_parts: Emphasis,
    /// `CET` when an abbreviation brought this row: shown as `CET · ` before the country.
    pub abbreviation: Option<String>,
    /// The query was this offset: emphasise the offset column.
    pub offset_matched: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Results {
    pub entries: Vec<Entry>,
    /// The row to highlight on open: the first result, or in the browse list the first place
    /// not yet added.
    pub highlight: Option<usize>,
    /// `No place found for “…”.`
    pub message: Option<String>,
}

/// A city to list, or the plain `UTC` zone.
#[derive(Clone, Copy)]
enum Found {
    Utc,
    City(&'static City),
}

impl Found {
    fn name(self) -> &'static str {
        match self {
            Self::Utc => "UTC",
            Self::City(city) => city.name,
        }
    }

    fn country(self) -> &'static str {
        match self {
            Self::Utc => "",
            Self::City(city) => city.country,
        }
    }

    fn zone(self) -> &'static str {
        match self {
            Self::Utc => "UTC",
            Self::City(city) => city.zone,
        }
    }
}

struct Context<'a> {
    now: Timestamp,
    moment: Timestamp,
    places: &'a [Place],
}

impl Context<'_> {
    fn entry(&self, found: Found, folded_query: &str) -> Entry {
        let tz = clock::zone(found.zone()).unwrap_or(TimeZone::UTC);
        let here = self.now.to_zoned_datetime(tz.clone());
        let name_match = matched(found.name(), folded_query);
        // A country is matched by its whole name or from three letters, and only if the city
        // name is not what matched.
        let by_country = name_match.is_none()
            && (folded_query.chars().count() >= rules::MIN_PARTIAL_CHARS
                || fold(found.country()) == folded_query);
        let country_match = by_country
            .then(|| matched(found.country(), folded_query))
            .flatten();
        Entry {
            heading: None,
            name: found.name().to_owned(),
            country: found.country().to_owned(),
            zone: found.zone().to_owned(),
            offset: clock::utc_offset(tz.to_offset(self.moment)),
            time: clock::hour_minute(here.datetime()),
            added: self
                .places
                .iter()
                .position(|p| p.name == found.name() && p.zone == found.zone()),
            name_parts: Emphasis::new(found.name(), name_match),
            country_parts: Emphasis::new(found.country(), country_match),
            abbreviation: None,
            offset_matched: false,
        }
    }
}

/// The bytes of `text` whose folded form starts with `folded_query`.
fn matched(text: &str, folded_query: &str) -> Option<Range<usize>> {
    if folded_query.is_empty() || !fold(text).starts_with(folded_query) {
        return None;
    }
    let mut folded = 0;
    for (start, c) in text.char_indices() {
        folded += fold(c.encode_utf8(&mut [0; 4])).len();
        if folded >= folded_query.len() {
            let mut end = start + c.len_utf8();
            // Keep the combining marks of a decomposed name with their letter.
            while let Some(next) = text[end..].chars().next()
                && fold(next.encode_utf8(&mut [0; 4])).is_empty()
            {
                end += next.len_utf8();
            }
            return Some(0..end);
        }
    }
    None
}

/// `Popular`, then every zone under its largest city, west to east.
fn browse(context: &Context) -> Vec<Entry> {
    let mut entries: Vec<Entry> = POPULAR
        .iter()
        .filter_map(|(name, country)| cities::find(name, country))
        .map(|city| context.entry(Found::City(city), ""))
        .collect();
    if let Some(first) = entries.first_mut() {
        first.heading = Some("Popular");
    }
    let mut zones = HashSet::new();
    let mut all: Vec<(i32, Found)> = CITIES
        .iter()
        .filter(|city| zones.insert(city.zone))
        .map(Found::City)
        .chain([Found::Utc])
        .map(|found| {
            let tz = clock::zone(found.zone()).unwrap_or(TimeZone::UTC);
            (tz.to_offset(context.moment).seconds(), found)
        })
        .collect();
    all.sort_by_key(|(offset, found)| (*offset, found.name()));
    let popular = entries.len();
    entries.extend(all.into_iter().map(|(_, found)| context.entry(found, "")));
    if let Some(first) = entries.get_mut(popular) {
        first.heading = Some("All time zones");
    }
    entries
}

/// The dropdown for `query`. `moment` is the selected moment (offsets), `now` the current time.
pub fn search(query: &str, now: Timestamp, moment: Timestamp, places: &[Place]) -> Results {
    let context = Context {
        now,
        moment,
        places,
    };
    let text = query.trim();
    if text.is_empty() {
        let entries = browse(&context);
        let highlight = entries.iter().position(|e| e.added.is_none());
        return Results {
            entries,
            highlight,
            message: None,
        };
    }
    let folded = fold(&text.chars().take(MAX_QUERY_CHARS).collect::<String>());
    let found = if text.chars().count() > MAX_QUERY_CHARS {
        rules::Filtered::default()
    } else {
        rules::filter(&folded, moment)
    };
    let entries: Vec<Entry> = found
        .list
        .into_iter()
        .take(MAX_RESULTS)
        .enumerate()
        .map(|(index, result)| {
            let mut entry = context.entry(result, &folded);
            entry.offset_matched = found.by_offset;
            entry.abbreviation = (index < found.by_abbreviation).then(|| folded.to_uppercase());
            entry
        })
        .collect();
    let message = entries.is_empty().then(|| {
        let shown: String = text.chars().take(MAX_QUERY_CHARS).collect();
        format!("No place found for “{shown}”.")
    });
    Results {
        highlight: (!entries.is_empty()).then_some(0),
        entries,
        message,
    }
}
