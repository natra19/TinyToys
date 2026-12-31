//! Unit conversion for the Converter: the unit table, the query grammar, number reading and
//! writing by locale separators, and the arithmetic. No IO; the separators are passed in.

mod convert;
mod error;
mod number;
mod query;
mod table;
mod words;

pub use convert::{Answer, common_conversions, convert, convert_field, target_for};
pub use error::UnitsError;
pub use number::{Separators, format_exact, format_value, parse_number, without_noise};
pub use query::{Alternative, Reading, Slot, read_query};
pub use table::{Category, Unit};

#[cfg(test)]
mod tests;
