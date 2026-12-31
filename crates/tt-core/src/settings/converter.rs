//! `[converter]`: remembered choices and the places of the Time zones tab. Typed input is never
//! stored.

use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};

use super::values::ranged;
use crate::Hotkey;
use crate::hotkey::optional;
use crate::units::{Category, Unit};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConverterTab {
    #[default]
    Units,
    Time,
    Zones,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TimeMode {
    #[default]
    Instant,
    Duration,
    Difference,
    Add,
}

/// A row of the Time zones tab. `zone` is an IANA id; this crate has no zone database, so the
/// Converter module checks it and ignores a place whose zone it does not know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    pub zone: String,
}

/// `[converter]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Converter {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
    pub last_tab: ConverterTab,
    pub time_mode: TimeMode,
    pub category: Category,
    /// Category id to the From and To unit ids.
    pub units: BTreeMap<String, [String; 2]>,
    /// Empty until the first-run list is saved.
    #[serde(deserialize_with = "places")]
    pub places: Vec<Place>,
    /// Index into `places`.
    #[serde(deserialize_with = "home")]
    pub home: u8,
    #[serde(deserialize_with = "work_start")]
    pub work_start: u8,
    #[serde(deserialize_with = "work_end")]
    pub work_end: u8,
}

impl Converter {
    pub const MAX_PLACES: usize = 12;
    pub const WORK_START: RangeInclusive<u8> = 0..=23;
    pub const WORK_END: RangeInclusive<u8> = 1..=24;

    /// Resets the values that are wrong only in combination and returns their keys.
    pub(super) fn drop_inconsistent(&mut self) -> Vec<String> {
        let defaults = Self::default();
        let mut dropped = Vec::new();
        self.units.retain(|category, pair| {
            let known = pair
                .iter()
                .all(|id| Unit::by_id(id).is_some_and(|unit| unit.category.id() == category));
            if !known {
                dropped.push(format!("units.{category}"));
            }
            known
        });
        if usize::from(self.home) >= self.places.len().max(1) {
            self.home = defaults.home;
            dropped.push("home".to_owned());
        }
        if self.work_start >= self.work_end {
            (self.work_start, self.work_end) = (defaults.work_start, defaults.work_end);
            dropped.extend(["work_start", "work_end"].map(str::to_owned));
        }
        dropped
    }
}

fn places<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Place>, D::Error> {
    let places = Vec::<Place>::deserialize(deserializer)?;
    if places.len() > Converter::MAX_PLACES {
        return Err(serde::de::Error::custom("too many places"));
    }
    Ok(places)
}

fn home<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, 0..=Converter::MAX_PLACES as u8 - 1)
}

// The order of the two hours is checked once both are read.
fn work_start<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, Converter::WORK_START)
}

fn work_end<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u8, D::Error> {
    ranged(deserializer, Converter::WORK_END)
}

impl Default for Converter {
    fn default() -> Self {
        Self {
            enabled: true,
            open_hotkey: None,
            last_tab: ConverterTab::Units,
            time_mode: TimeMode::Instant,
            category: Category::Length,
            units: BTreeMap::new(),
            places: Vec::new(),
            home: 0,
            work_start: 9,
            work_end: 17,
        }
    }
}

#[cfg(test)]
mod tests;
