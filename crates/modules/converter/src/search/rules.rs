//! Filter rules 1 to 4: offset, abbreviation, country, city name and zone id.

use std::collections::HashSet;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use tt_core::fold::fold;

use super::{Found, MAX_RESULTS};
use crate::cities::{self, CITIES, City};
use crate::clock;

/// Below this many results the zone ids are searched too.
const FEW_RESULTS: usize = 8;
/// Shorter queries do not reach city aliases or unfinished country names.
pub(super) const MIN_PARTIAL_CHARS: usize = 3;

/// `name/country code` of each candidate; `UTC` is the plain zone.
pub(super) const ABBREVIATIONS: &[(&str, &[&str])] = &[
    ("utc", &["UTC"]),
    ("gmt", &["UTC", "London/GB"]),
    ("bst", &["London/GB", "Dhaka/BD"]),
    ("wet", &["Lisbon/PT"]),
    ("cet", &["Paris/FR", "Berlin/DE"]),
    ("cest", &["Paris/FR", "Berlin/DE"]),
    ("eet", &["Athens/GR", "Kyiv/UA"]),
    ("msk", &["Moscow/RU"]),
    ("ist", &["Kolkata/IN", "Dublin/IE", "Jerusalem/IL"]),
    ("pkt", &["Karachi/PK"]),
    ("ict", &["Ho Chi Minh City/VN", "Bangkok/TH"]),
    ("wib", &["Jakarta/ID"]),
    ("hkt", &["Hong Kong/HK"]),
    ("sgt", &["Singapore/SG"]),
    (
        "cst",
        &["Chicago/US", "Shanghai/CN", "Havana/CU", "Taipei/TW"],
    ),
    ("cdt", &["Chicago/US", "Havana/CU"]),
    ("jst", &["Tokyo/JP"]),
    ("kst", &["Seoul/KR"]),
    ("awst", &["Perth/AU"]),
    ("acst", &["Adelaide/AU", "Darwin/AU"]),
    ("acdt", &["Adelaide/AU"]),
    ("aest", &["Sydney/AU", "Brisbane/AU"]),
    ("aedt", &["Sydney/AU"]),
    ("nzst", &["Auckland/NZ"]),
    ("nzdt", &["Auckland/NZ"]),
    ("est", &["New York City/US", "Panama City/PA"]),
    ("edt", &["New York City/US"]),
    ("mst", &["Denver/US", "Phoenix/US"]),
    ("mdt", &["Denver/US"]),
    ("pst", &["Los Angeles/US", "Manila/PH"]),
    ("pdt", &["Los Angeles/US"]),
    ("akst", &["Anchorage/US"]),
    ("hst", &["Honolulu/US"]),
    ("ast", &["Halifax/CA", "Riyadh/SA"]),
    ("brt", &["Sao Paulo/BR"]),
    ("sast", &["Johannesburg/ZA"]),
    ("eat", &["Nairobi/KE"]),
    ("wat", &["Lagos/NG"]),
    ("gst", &["Dubai/AE"]),
];

const COUNTRY_ALIASES: &[(&str, &str)] = &[
    ("uk", "GB"),
    ("usa", "US"),
    ("america", "US"),
    ("korea", "KR"),
    ("vietnam", "VN"),
    ("viet nam", "VN"),
    ("russia", "RU"),
];

pub(super) const CITY_ALIASES: &[(&str, &str)] = &[
    ("saigon", "Ho Chi Minh City/VN"),
    ("bombay", "Mumbai/IN"),
    ("calcutta", "Kolkata/IN"),
    ("kiev", "Kyiv/UA"),
    ("rangoon", "Yangon/MM"),
    ("peking", "Beijing/CN"),
];

pub(super) fn lookup(candidate: &str) -> Option<Found> {
    if candidate == "UTC" {
        return Some(Found::Utc);
    }
    let (name, country) = candidate.split_once('/')?;
    cities::find(name, country).map(Found::City)
}

/// Seconds of `+7`, `-3:30`, `utc+05:45`, `gmt+1` (already folded).
fn offset_query(query: &str) -> Option<i32> {
    let rest = query
        .strip_prefix("utc")
        .or_else(|| query.strip_prefix("gmt"))
        .unwrap_or(query)
        .trim_start();
    let (sign, rest) = match rest.strip_prefix('+') {
        Some(rest) => (1, rest),
        None => (-1, rest.strip_prefix(['-', '−'])?),
    };
    let (hours, minutes) = rest.split_once(':').unwrap_or((rest, "00"));
    let digits = |s: &str, widths: std::ops::RangeInclusive<usize>| {
        (widths.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse::<i32>().ok())
            .flatten()
    };
    let hours = digits(hours, 1..=2)?;
    let minutes = digits(minutes, 2..=2).filter(|m| *m < 60)?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// Every zone at that offset, under its largest city, the largest first.
fn by_offset(seconds: i32, moment: Timestamp) -> Vec<Found> {
    let matches = |id: &str| {
        let tz = clock::zone(id).unwrap_or(TimeZone::UTC);
        tz.to_offset(moment).seconds() == seconds
    };
    let mut zones = HashSet::new();
    let utc = (seconds == 0).then_some(Found::Utc);
    let cities = CITIES
        .iter()
        .filter(|city| zones.insert(city.zone) && matches(city.zone))
        .map(Found::City);
    utc.into_iter().chain(cities).collect()
}

/// Results in rule order, without repeats.
#[derive(Default)]
struct Collected {
    seen: HashSet<(&'static str, &'static str, &'static str)>,
    list: Vec<Found>,
}

impl Collected {
    fn extend(&mut self, found: impl IntoIterator<Item = Found>) {
        for found in found {
            if self.list.len() >= MAX_RESULTS {
                return;
            }
            if self
                .seen
                .insert((found.name(), found.zone(), found.country()))
            {
                self.list.push(found);
            }
        }
    }
}

fn cities_where(test: impl Fn(&City) -> bool) -> impl Iterator<Item = Found> {
    CITIES
        .iter()
        .filter(move |city| test(city))
        .map(Found::City)
}

#[derive(Default)]
pub(super) struct Filtered {
    pub list: Vec<Found>,
    /// How many leading results came from an abbreviation.
    pub by_abbreviation: usize,
    pub by_offset: bool,
}

pub(super) fn filter(query: &str, moment: Timestamp) -> Filtered {
    if let Some(seconds) = offset_query(query) {
        let mut found = by_offset(seconds, moment);
        found.truncate(MAX_RESULTS);
        return Filtered {
            list: found,
            by_offset: true,
            ..Filtered::default()
        };
    }
    let partial = query.chars().count() >= MIN_PARTIAL_CHARS;
    let mut out = Collected::default();
    if let Some((_, candidates)) = ABBREVIATIONS.iter().find(|(a, _)| *a == query) {
        out.extend(candidates.iter().filter_map(|c| lookup(c)));
    }
    let by_abbreviation = out.list.len();
    let code = COUNTRY_ALIASES
        .iter()
        .find(|(alias, _)| *alias == query)
        .map(|(_, code)| *code);
    out.extend(cities_where(|c| {
        c.folded_country == query || Some(c.country_code) == code
    }));
    out.extend(
        CITY_ALIASES
            .iter()
            .filter(|(alias, _)| partial && alias.starts_with(query))
            .filter_map(|(_, city)| lookup(city)),
    );
    out.extend(cities_where(|c| {
        c.folded_name.starts_with(query) || c.folded_ascii.starts_with(query)
    }));
    if partial {
        out.extend(cities_where(|c| c.folded_country.starts_with(query)));
    }
    if out.list.len() < FEW_RESULTS {
        let mut zones = HashSet::new();
        let id = query.replace(' ', "_");
        out.extend(cities_where(|c| fold(c.zone).contains(&id)).filter(|f| zones.insert(f.zone())));
    }
    Filtered {
        list: out.list,
        by_abbreviation,
        by_offset: false,
    }
}
