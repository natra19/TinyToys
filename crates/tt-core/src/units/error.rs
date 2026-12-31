//! What can go wrong, worded as in the spec's error table.

use super::Category;

/// The longest part of the typed text a message quotes, in characters.
const QUOTED: usize = 60;

/// The text as a message quotes it.
pub(super) fn quoted(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(QUOTED) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum UnitsError {
    #[error("Couldn't read “{0}”.")]
    Unreadable(String),
    #[error("Add a unit, for example km or °C.")]
    MissingUnit,
    #[error("Unknown unit “{0}”.")]
    UnknownUnit(String),
    #[error("Can't convert {} to {}.", from.name().to_lowercase(), to.name().to_lowercase())]
    DifferentCategories { from: Category, to: Category },
    #[error("Add units of the same kind.")]
    MixedCompound,
    #[error("Couldn't read “{text}”. Use {decimal} for decimals.")]
    BadField { text: String, decimal: char },
    #[error("Fuel use must be above zero.")]
    FuelNotPositive,
    #[error("Out of range.")]
    OutOfRange,
}
