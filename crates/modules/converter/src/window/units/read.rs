//! Reads the source side of the Units tab and writes the other one.

use tt_core::units::{
    Alternative, Answer, Category, Reading, Separators, Unit, UnitsError, convert, convert_field,
    format_exact, format_value, read_query, target_for,
};

use super::{NOT_AVAILABLE, Units};
use crate::ui::UnitsData;

const HINT: &str = "Type a number, or a value with units like 5 ft 3 in.";

/// What typed units add up to.
pub(super) struct Typed {
    /// The sum, in the smallest unit used.
    pub(super) value: f64,
    /// `ft + in`, where several units are typed.
    pub(super) label: Option<String>,
    /// The text names the unit to convert to.
    pub(super) target: bool,
}

/// What one reading found, besides the fields.
#[derive(Default)]
pub(super) struct Outcome {
    pub(super) read_as: String,
    pub(super) error: bool,
    pub(super) answer: Option<Answer>,
    pub(super) alternatives: Vec<Alternative>,
    /// The source value and its unit, which the common units convert.
    pub(super) value: Option<(f64, &'static Unit)>,
    pub(super) typed: Option<Typed>,
}

impl Outcome {
    fn hint() -> Self {
        Self {
            read_as: HINT.to_owned(),
            ..Self::default()
        }
    }

    fn failed(reason: &UnitsError) -> Self {
        Self {
            read_as: reason.to_string(),
            error: true,
            ..Self::default()
        }
    }
}

impl Units {
    pub(super) fn read_input(&mut self, data: &UnitsData<'_>, retarget: bool) -> Outcome {
        let text = data.get_query();
        if text.trim().is_empty() {
            data.set_to_text("".into());
            return Outcome::hint();
        }
        if self.to.category != self.from.category {
            self.to = target_for(self.from, None);
        }
        if let Some((held, value)) = &self.held
            && *held == text
        {
            return self.read_number(data, *value);
        }
        // a result that moved into the input may still carry its sign
        let number = text.trim().trim_start_matches('≈').trim();
        if is_number(number, self.separators) {
            return match convert_field(number, self.from, self.to, self.separators) {
                Ok((value, _)) => self.read_number(data, value),
                Err(reason) => {
                    data.set_to_text(NOT_AVAILABLE.into());
                    Outcome::failed(&reason)
                }
            };
        }
        self.read_units(data, &text, retarget)
    }

    fn read_number(&self, data: &UnitsData<'_>, value: f64) -> Outcome {
        match convert(value, self.from, self.to) {
            Ok(answer) => {
                data.set_to_text(answer.shown(self.separators).into());
                Outcome {
                    read_as: format!(
                        "Read as: {} {}",
                        format_exact(value, self.separators),
                        self.from.symbol
                    ),
                    answer: Some(answer),
                    value: Some((value, self.from)),
                    ..Outcome::default()
                }
            }
            Err(reason) => {
                data.set_to_text(NOT_AVAILABLE.into());
                Outcome::failed(&reason)
            }
        }
    }

    fn read_units(&mut self, data: &UnitsData<'_>, text: &str, retarget: bool) -> Outcome {
        let reading = match reading(text, &self.chosen, self.separators) {
            Ok(reading) => reading,
            Err(reason) => {
                data.set_to_text("".into());
                return Outcome::failed(&reason);
            }
        };
        let (value, from) = reading.source();
        let last = self.pairs.get(from.category.id());
        let last = last
            .and_then(|[_, to]| Unit::by_id(to))
            .filter(|to| to.id != from.id);
        self.category = from.category;
        self.from = from;
        if let Some(target) = reading.target() {
            self.to = target;
        } else if retarget || self.to.category != from.category {
            self.to = target_for(from, last);
        }

        let mut read_as = reading.read_as(self.separators);
        let parts = parts_of(&read_as, &reading);
        let count = parts.split(" + ").count();
        let symbols = symbols(parts, from.category);
        if count > 1 {
            let sum = format!(
                " ({} {})",
                format_value(value, self.separators),
                from.symbol
            );
            let at = parts.len();
            read_as.insert_str(at, &sum);
        }
        let mut outcome = Outcome {
            read_as: format!("Read as: {read_as}"),
            alternatives: reading.alternatives(),
            value: Some((value, from)),
            typed: Some(Typed {
                value,
                label: (symbols.len() > 1).then(|| symbols.join(" + ")),
                target: reading.target().is_some(),
            }),
            ..Outcome::default()
        };
        match convert(value, from, self.to) {
            Ok(answer) => {
                data.set_to_text(answer.shown(self.separators).into());
                outcome.answer = Some(answer);
            }
            Err(reason) => {
                data.set_to_text(NOT_AVAILABLE.into());
                outcome.read_as = reason.to_string();
                outcome.error = true;
            }
        }
        outcome
    }

    /// The edited result is the source: the input shows what it comes from.
    pub(super) fn read_result(&mut self, data: &UnitsData<'_>) -> Outcome {
        let text = data.get_to_text();
        self.held = None;
        if text.trim().is_empty() {
            data.set_query("".into());
            return Outcome::hint();
        }
        // a result that was edited may still carry its sign
        let number = text.trim().trim_start_matches('≈').trim();
        match convert_field(number, self.to, self.from, self.separators) {
            Ok((value, answer)) => {
                let shown = slint::SharedString::from(answer.shown(self.separators));
                self.held = Some((shown.clone(), answer.value));
                data.set_query(shown);
                Outcome {
                    read_as: format!(
                        "Read as: {} {}",
                        format_exact(value, self.separators),
                        self.to.symbol
                    ),
                    answer: Some(answer),
                    value: Some((value, self.to)),
                    ..Outcome::default()
                }
            }
            Err(reason) => {
                data.set_query("".into());
                Outcome::failed(&reason)
            }
        }
    }
}

/// The query with the `Use …` choices applied.
fn reading(
    text: &str,
    chosen: &[Alternative],
    separators: Separators,
) -> Result<Reading, UnitsError> {
    let mut reading = read_query(text, separators)?;
    for &alternative in chosen {
        reading.choose(alternative);
    }
    Ok(reading)
}

/// Whether the text is meant as a number alone: digits, separators, a sign, an exponent.
fn is_number(text: &str, separators: Separators) -> bool {
    let part = |c: char| {
        c.is_ascii_digit()
            || c.is_whitespace()
            || matches!(c, '.' | ',' | '+' | '-' | '−' | 'e' | 'E')
            || c == separators.decimal
            || separators
                .group
                .is_some_and(|g| c == g || (g == '\'' && c == '’'))
    };
    // `5'` is five feet, also where the apostrophe groups digits
    text.chars().all(part)
        && text
            .chars()
            .any(|c| c.is_ascii_digit() || matches!(c, '.' | ','))
        && !text.ends_with(['\'', '’'])
}

/// The read-as text without its `to <unit>`.
fn parts_of<'a>(read_as: &'a str, reading: &Reading) -> &'a str {
    match reading.target() {
        Some(_) => read_as
            .rsplit_once(" to ")
            .map_or(read_as, |(parts, _)| parts),
        None => read_as,
    }
}

/// The symbols of the typed units, each once, from `5 ft + 3 in`.
fn symbols(parts: &str, category: Category) -> Vec<&'static str> {
    let mut found: Vec<&'static str> = Vec::new();
    for part in parts.split(" + ") {
        let ends = |word: &str| {
            part.strip_suffix(word)
                .is_some_and(|number| number.ends_with(' '))
        };
        let unit = category
            .units()
            .flat_map(|unit| [unit.symbol, unit.name, unit.plural].map(|word| (word, unit)))
            .filter(|(word, _)| ends(word))
            .max_by_key(|(word, _)| word.len());
        if let Some((_, unit)) = unit
            && !found.contains(&unit.symbol)
        {
            found.push(unit.symbol);
        }
    }
    found
}

/// The longest start of the query that names no target and reads the same values; `None` where
/// dropping the target would change what is left.
pub(super) fn without_target(
    text: &str,
    chosen: &[Alternative],
    separators: Separators,
) -> Option<String> {
    let whole = reading(text, chosen, separators).ok()?;
    let read_as = whole.read_as(separators);
    let wanted = parts_of(&read_as, &whole);
    let ends = text.char_indices().map(|(at, _)| at).skip(1);
    let ends: Vec<usize> = ends.collect();
    ends.into_iter().rev().find_map(|end| {
        let rest = text[..end].trim();
        let found = reading(rest, chosen, separators).ok()?;
        let same = found.target().is_none()
            && found.source() == whole.source()
            && found.read_as(separators) == wanted;
        same.then(|| rest.to_owned())
    })
}
