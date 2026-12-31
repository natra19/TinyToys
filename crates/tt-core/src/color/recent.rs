//! The recent colours, and their text in `colors.toml`. Reading and writing the file is the
//! caller's job.

use toml::{Table, Value};

use super::format::{hex, parse_hex};
use crate::module::Rgb;

const KEY: &str = "colors";

/// The text is not a history this app can safely rewrite, so the file is to stay untouched.
#[derive(Debug, thiserror::Error)]
pub enum RecentError {
    #[error("the colour history is not valid TOML")]
    Syntax(#[source] toml::de::Error),
    #[error("\"colors\" in the colour history is not a list")]
    NotAList,
}

/// Picked colours, newest first, without duplicates.
#[derive(Clone, Debug, Default)]
pub struct Recent {
    colors: Vec<Rgb>,
    /// Keys this version does not know, written back as they were.
    unknown: Table,
}

impl Recent {
    /// Entries that are not `"#RRGGBB"` are skipped, and so are repeats.
    pub fn parse(text: &str) -> Result<Self, RecentError> {
        let mut unknown: Table = text.parse().map_err(RecentError::Syntax)?;
        let entries = match unknown.remove(KEY) {
            None => Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(_) => return Err(RecentError::NotAList),
        };
        let mut colors = Vec::new();
        for color in entries.iter().filter_map(|entry| entry.as_str()) {
            if let Some(color) = parse_hex(color)
                && !colors.contains(&color)
            {
                colors.push(color);
            }
        }
        Ok(Self { colors, unknown })
    }

    /// Puts `color` first and keeps at most `limit` colours.
    pub fn add(&mut self, color: Rgb, limit: usize) {
        self.remove(color);
        self.colors.insert(0, color);
        self.trim(limit);
    }

    pub fn remove(&mut self, color: Rgb) {
        self.colors.retain(|&kept| kept != color);
    }

    pub fn clear(&mut self) {
        self.colors.clear();
    }

    /// Drops the oldest colours beyond `limit`.
    pub fn trim(&mut self, limit: usize) {
        self.colors.truncate(limit);
    }

    /// Newest first.
    pub fn colors(&self) -> &[Rgb] {
        &self.colors
    }

    /// The text of `colors.toml`.
    pub fn to_text(&self) -> String {
        let mut document = self.unknown.clone();
        let colors = self.colors.iter().map(|&color| Value::String(hex(color)));
        document.insert(KEY.to_owned(), Value::Array(colors.collect()));
        document.to_string()
    }
}

#[cfg(test)]
mod tests;
