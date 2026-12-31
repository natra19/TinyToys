//! `[compare_format]`: remembered view choices and the window size. Content, file names and
//! paths are never stored.

use std::ops::RangeInclusive;

use serde::{Deserialize, Deserializer, Serialize};

use super::values::ranged;
use crate::Hotkey;
use crate::hotkey::optional;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CompareTab {
    #[default]
    Format,
    Compare,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Indent {
    #[default]
    #[serde(rename = "2")]
    Two,
    #[serde(rename = "4")]
    Four,
    #[serde(rename = "tab")]
    Tab,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OutputView {
    #[default]
    Text,
    Tree,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiffView {
    #[default]
    SideBySide,
    Unified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Whitespace {
    /// "None" in the window: whitespace counts.
    #[default]
    Keep,
    Trailing,
    All,
}

/// `[compare_format]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompareFormat {
    pub enabled: bool,
    #[serde(with = "optional")]
    pub open_hotkey: Option<Hotkey>,
    pub tab: CompareTab,
    pub indent: Indent,
    pub output_view: OutputView,
    pub diff_view: DiffView,
    pub whitespace: Whitespace,
    pub ignore_case: bool,
    pub ignore_line_endings: bool,
    pub collapse_unchanged: bool,
    #[serde(deserialize_with = "window_width")]
    pub window_width: u16,
    #[serde(deserialize_with = "window_height")]
    pub window_height: u16,
}

impl CompareFormat {
    /// Logical pixels; the smallest is the minimum window size.
    pub const WINDOW_WIDTH: RangeInclusive<u16> = 720..=u16::MAX;
    pub const WINDOW_HEIGHT: RangeInclusive<u16> = 480..=u16::MAX;
}

fn window_width<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, CompareFormat::WINDOW_WIDTH)
}

fn window_height<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u16, D::Error> {
    ranged(deserializer, CompareFormat::WINDOW_HEIGHT)
}

impl Default for CompareFormat {
    fn default() -> Self {
        Self {
            enabled: true,
            open_hotkey: None,
            tab: CompareTab::Format,
            indent: Indent::Two,
            output_view: OutputView::Text,
            diff_view: DiffView::SideBySide,
            whitespace: Whitespace::Keep,
            ignore_case: false,
            ignore_line_endings: true,
            collapse_unchanged: true,
            window_width: 1000,
            window_height: 680,
        }
    }
}

#[cfg(test)]
mod tests;
