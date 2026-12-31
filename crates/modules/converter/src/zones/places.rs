//! The list of places and which one is home.

use jiff::tz::TimeZone;
use thiserror::Error;
use tt_core::settings::{Converter, Place};

use crate::cities;
use crate::clock;

pub const MAX_PLACES: usize = Converter::MAX_PLACES;
/// A stored name longer than this was not written by the app.
const MAX_NAME_CHARS: usize = 100;

pub(crate) fn time_zone(place: &Place) -> TimeZone {
    clock::zone(&place.zone).unwrap_or(TimeZone::UTC)
}

fn is_valid(place: &Place) -> bool {
    !place.name.trim().is_empty()
        && place.name.chars().count() <= MAX_NAME_CHARS
        && !place.name.chars().any(char::is_control)
        && clock::zone(&place.zone).is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("You can keep up to 12 places.")]
pub struct PlacesFull;

/// What [`Places::remove`] took out, for Undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Removed {
    pub place: Place,
    pub index: usize,
}

/// Never empty, at most [`MAX_PLACES`] long, always with a home.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Places {
    list: Vec<Place>,
    home: usize,
}

impl Places {
    /// The stored list and home index; invalid entries are dropped, and an empty result is the
    /// first-run list. A home that is out of range or dropped falls back to the first place.
    pub fn from_stored(stored: Vec<Place>, home: usize, system: &TimeZone) -> Self {
        let mut list = Vec::new();
        let mut new_home = 0;
        for (index, place) in stored.into_iter().enumerate() {
            if list.len() < MAX_PLACES && is_valid(&place) && !list.contains(&place) {
                if index == home {
                    new_home = list.len();
                }
                list.push(place);
            }
        }
        if list.is_empty() {
            return Self::first_run(system);
        }
        Self {
            list,
            home: new_home,
        }
    }

    /// Home for the system zone, then London and New York City.
    pub fn first_run(system: &TimeZone) -> Self {
        let mut list = vec![Place {
            name: clock::zone_name(system),
            zone: system.iana_name().unwrap_or("UTC").to_owned(),
        }];
        for (name, country) in [("London", "GB"), ("New York City", "US")] {
            if let Some(city) = cities::find(name, country) {
                let place = Place {
                    name: city.name.to_owned(),
                    zone: city.zone.to_owned(),
                };
                if !list.contains(&place) {
                    list.push(place);
                }
            }
        }
        Self { list, home: 0 }
    }

    pub fn list(&self) -> &[Place] {
        &self.list
    }

    pub fn home_index(&self) -> usize {
        self.home
    }

    pub fn home(&self) -> &Place {
        &self.list[self.home]
    }

    /// Appends the place and returns its index; one already listed returns the existing index.
    /// A place with a zone the database does not know is kept as given but shown as UTC, so
    /// only add entries that came from [`crate::search`].
    pub fn add(&mut self, place: Place) -> Result<usize, PlacesFull> {
        if let Some(index) = self.list.iter().position(|p| *p == place) {
            return Ok(index);
        }
        if self.list.len() >= MAX_PLACES {
            return Err(PlacesFull);
        }
        self.list.push(place);
        Ok(self.list.len() - 1)
    }

    /// Home cannot be removed; returns `None` for it and for a bad index.
    pub fn remove(&mut self, index: usize) -> Option<Removed> {
        if index == self.home || index >= self.list.len() {
            return None;
        }
        let place = self.list.remove(index);
        if index < self.home {
            self.home -= 1;
        }
        Some(Removed { place, index })
    }

    /// Puts a removed place back where it was. Does nothing when the list is full meanwhile.
    pub fn undo(&mut self, removed: Removed) -> Result<usize, PlacesFull> {
        if let Some(index) = self.list.iter().position(|p| *p == removed.place) {
            return Ok(index);
        }
        if self.list.len() >= MAX_PLACES {
            return Err(PlacesFull);
        }
        let index = removed.index.min(self.list.len());
        self.list.insert(index, removed.place);
        if index <= self.home {
            self.home += 1;
        }
        Ok(index)
    }

    /// Moves one place up (`-1`) or down (`1`) and returns its new index.
    pub fn move_by(&mut self, index: usize, by: isize) -> usize {
        let Some(target) = index
            .checked_add_signed(by)
            .filter(|t| *t < self.list.len() && index < self.list.len())
        else {
            return index;
        };
        let home = self.home().clone();
        let place = self.list.remove(index);
        self.list.insert(target, place);
        self.home = self.list.iter().position(|p| *p == home).unwrap_or(0);
        target
    }

    pub fn set_home(&mut self, index: usize) {
        if index < self.list.len() {
            self.home = index;
        }
    }
}
