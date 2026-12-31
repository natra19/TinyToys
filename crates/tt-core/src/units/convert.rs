//! The arithmetic, the two-field mode and the common-units list.

use super::error::{UnitsError, quoted};
use super::number::{Separators, parse_number, write_rounded};
use super::table::{Category, Scale, Unit};

const BELOW_ZERO_NOTE: &str = "Below absolute zero.";

/// A converted value and how to write it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Answer {
    pub value: f64,
    pub unit: &'static Unit,
    /// The temperature is under 0 K.
    pub below_absolute_zero: bool,
}

impl Answer {
    /// The result as shown: grouped, with `≈ ` when rounding changed it.
    pub fn shown(&self, separators: Separators) -> String {
        let written = write_rounded(self.value, separators, true);
        match written.approximate {
            true => format!("≈ {}", written.text),
            false => written.text,
        }
    }

    /// Copy: the shown digits, no grouping, no `≈`.
    pub fn copy_text(&self, separators: Separators) -> String {
        write_rounded(self.value, separators, false).text
    }

    /// Copy with unit.
    pub fn copy_with_unit(&self, separators: Separators) -> String {
        format!("{} {}", self.copy_text(separators), self.unit.symbol)
    }

    pub fn note(&self) -> Option<&'static str> {
        self.below_absolute_zero.then_some(BELOW_ZERO_NOTE)
    }
}

fn kelvin(value: f64, scale: Scale) -> Option<f64> {
    match scale {
        Scale::Celsius => Some(value + 273.15),
        Scale::Fahrenheit => Some((value + 459.67) * 5.0 / 9.0),
        Scale::Kelvin => Some(value),
        Scale::Linear(_) | Scale::LitresPer100Km => None,
    }
}

/// Rounds a temperature to 10 decimals, which removes the noise of the offsets.
fn ten_decimals(value: f64) -> f64 {
    if value.abs() < 1e15 {
        (value * 1e10).round() / 1e10
    } else {
        value
    }
}

fn arithmetic(value: f64, from: Scale, to: Scale) -> Result<f64, UnitsError> {
    Ok(match (from, to) {
        (Scale::Linear(from), Scale::Linear(to)) => value * from / to,
        // L/100 km and km/L (factor 1 in the base) are reciprocals.
        (Scale::LitresPer100Km, Scale::Linear(to)) => 100.0 / value / to,
        (Scale::Linear(from), Scale::LitresPer100Km) => 100.0 / (value * from),
        (Scale::LitresPer100Km, Scale::LitresPer100Km) => value,
        _ => {
            let kelvin = kelvin(value, from).ok_or(UnitsError::OutOfRange)?;
            ten_decimals(match to {
                Scale::Celsius => kelvin - 273.15,
                Scale::Fahrenheit => kelvin * 9.0 / 5.0 - 459.67,
                _ => kelvin,
            })
        }
    })
}

/// Converts a value between two units of one category.
pub fn convert(value: f64, from: &'static Unit, to: &'static Unit) -> Result<Answer, UnitsError> {
    if from.category != to.category {
        return Err(UnitsError::DifferentCategories {
            from: from.category,
            to: to.category,
        });
    }
    // Checked before the same-unit shortcut: no fuel use is zero or less in any unit.
    if from.category == Category::Fuel && value <= 0.0 {
        return Err(UnitsError::FuelNotPositive);
    }
    let result = match from.id == to.id {
        true => value,
        false => arithmetic(value, from.scale, to.scale)?,
    };
    if !value.is_finite() || !result.is_finite() {
        return Err(UnitsError::OutOfRange);
    }
    Ok(Answer {
        value: result,
        unit: to,
        below_absolute_zero: kelvin(value, from.scale).is_some_and(|k| ten_decimals(k) < 0.0),
    })
}

/// The two-field mode: the text of the edited field, its unit and the other field's unit.
/// Returns the value read and the other field.
pub fn convert_field(
    text: &str,
    from: &'static Unit,
    to: &'static Unit,
    separators: Separators,
) -> Result<(f64, Answer), UnitsError> {
    let value = parse_number(text, separators).ok_or_else(|| UnitsError::BadField {
        text: quoted(text),
        decimal: separators.decimal,
    })?;
    Ok((value, convert(value, from, to)?))
}

/// The value in the category's other common units, in table order.
pub fn common_conversions(
    value: f64,
    from: &'static Unit,
) -> Vec<(&'static Unit, Result<Answer, UnitsError>)> {
    from.category
        .common_units()
        .filter(|unit| unit.id != from.id)
        .map(|unit| (unit, convert(value, from, unit)))
        .collect()
}

/// The To unit when nothing names one: the last one used in the category, else the second of the
/// default pair, else (when that is the source) the first.
pub fn target_for(from: &'static Unit, last: Option<&'static Unit>) -> &'static Unit {
    let category: Category = from.category;
    if let Some(last) = last.filter(|unit| unit.category == category) {
        return last;
    }
    let (first, second) = category.default_pair();
    match second.id == from.id {
        true => first,
        false => second,
    }
}
