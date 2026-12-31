//! `<number> <unit> [<number> <unit>]... [(to | as | = | in) <unit>]`

use super::convert::{Answer, convert};
use super::error::{UnitsError, quoted};
use super::number::{Separators, format_exact, number_length, parse_number, without_noise};
use super::table::{Category, Unit};
use super::words::{self, Word};

/// The longest query read, in bytes.
const LONGEST: usize = 256;

/// Which unit of a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    /// The unit of the n-th number-unit pair.
    Part(usize),
    Target,
}

/// A `Use <label>` button.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Alternative {
    pub slot: Slot,
    pub unit: &'static Unit,
    pub label: &'static str,
}

struct Choice {
    word: Word,
    unit: &'static Unit,
}

impl Choice {
    fn new(word: Word) -> Option<Self> {
        let unit = *word.candidates.first()?;
        Some(Self { word, unit })
    }

    /// The category when every reading agrees on it.
    fn certain(&self) -> Option<Category> {
        let category = self.unit.category;
        let agree = self.word.candidates.iter().all(|c| c.category == category);
        agree.then_some(category)
    }

    /// Takes the first reading of that category, if there is one.
    fn prefer(&mut self, category: Category) {
        let found = self.word.candidates.iter().find(|c| c.category == category);
        if let Some(unit) = found {
            self.unit = unit;
        }
    }

    fn read_as(&self, value: f64) -> &'static str {
        match (self.word.chosen, value.abs() == 1.0) {
            (false, _) => self.unit.symbol,
            (true, true) => self.unit.name,
            (true, false) => self.unit.plural,
        }
    }
}

/// An understood query.
pub struct Reading {
    negative: bool,
    /// Magnitudes; the sign applies to their sum.
    parts: Vec<(f64, Choice)>,
    target: Option<Choice>,
}

impl Reading {
    fn sign(&self) -> f64 {
        if self.negative { -1.0 } else { 1.0 }
    }

    /// The From field: the number, or the sum of a compound in its smallest unit.
    pub fn source(&self) -> (f64, &'static Unit) {
        let mut smallest = self.parts[0].1.unit;
        for (_, choice) in &self.parts {
            if choice.unit.factor() < smallest.factor() {
                smallest = choice.unit;
            }
        }
        let sum: f64 = match self.parts.as_slice() {
            [(value, _)] => *value,
            parts => without_noise(
                parts
                    .iter()
                    .map(|(value, c)| value * c.unit.factor() / smallest.factor())
                    .sum(),
            ),
        };
        (self.sign() * sum, smallest)
    }

    /// The unit after the keyword, if one was given.
    pub fn target(&self) -> Option<&'static Unit> {
        self.target.as_ref().map(|choice| choice.unit)
    }

    /// The converted value; `None` when the query names no target.
    pub fn answer(&self) -> Option<Result<Answer, UnitsError>> {
        let (value, from) = self.source();
        self.target().map(|to| convert(value, from, to))
    }

    /// The text after `Read as: `.
    pub fn read_as(&self, separators: Separators) -> String {
        let parts: Vec<String> = self
            .parts
            .iter()
            .enumerate()
            .map(|(index, (value, choice))| {
                let signed = if index == 0 {
                    self.sign() * value
                } else {
                    *value
                };
                let number = format_exact(signed, separators);
                format!("{number} {}", choice.read_as(*value))
            })
            .collect();
        let mut text = parts.join(" + ");
        if let Some(target) = &self.target {
            text.push_str(" to ");
            text.push_str(target.read_as(0.0));
        }
        text
    }

    fn slots(&self) -> impl Iterator<Item = (Slot, &Choice)> {
        let parts = self.parts.iter().enumerate();
        parts
            .map(|(index, (_, choice))| (Slot::Part(index), choice))
            .chain(self.target.iter().map(|choice| (Slot::Target, choice)))
    }

    /// The category the units outside `slot` fix.
    fn category_beside(&self, slot: Slot) -> Option<Category> {
        let mut others = self.slots().filter(|(other, _)| *other != slot);
        others.next().map(|(_, choice)| choice.unit.category)
    }

    /// The other readings that still fit the rest of the query.
    pub fn alternatives(&self) -> Vec<Alternative> {
        let mut found = Vec::new();
        for (slot, choice) in self.slots() {
            let beside = self.category_beside(slot);
            let fitting = choice.word.candidates.iter().filter(|unit| {
                unit.id != choice.unit.id && beside.is_none_or(|c| c == unit.category)
            });
            found.extend(fitting.map(|unit| Alternative {
                slot,
                unit,
                label: if unit.id == "t" { "tonne" } else { unit.symbol },
            }));
        }
        found
    }

    /// Applies a `Use <label>` button.
    pub fn choose(&mut self, alternative: Alternative) {
        let choice = match alternative.slot {
            Slot::Part(index) => self.parts.get_mut(index).map(|(_, choice)| choice),
            Slot::Target => self.target.as_mut(),
        };
        if let Some(choice) = choice
            && choice.word.candidates.contains(&alternative.unit)
        {
            choice.unit = alternative.unit;
        }
    }

    /// Settles words like `oz` by the other units, then checks that all agree.
    fn settle(mut self) -> Result<Self, UnitsError> {
        let parts = self.parts.iter().map(|(_, choice)| choice);
        let mut all = parts.chain(self.target.iter());
        if let Some(category) = all.find_map(Choice::certain) {
            self.parts.iter_mut().for_each(|(_, c)| c.prefer(category));
            self.target.iter_mut().for_each(|c| c.prefer(category));
        }
        let category = self.parts[0].1.unit.category;
        if self.parts.iter().any(|(_, c)| c.unit.category != category) {
            return Err(UnitsError::MixedCompound);
        }
        match self.target() {
            Some(to) if to.category != category => Err(UnitsError::DifferentCategories {
                from: category,
                to: to.category,
            }),
            _ => Ok(self),
        }
    }
}

struct Parser<'a> {
    query: &'a str,
    rest: &'a str,
    separators: Separators,
}

impl<'a> Parser<'a> {
    fn unreadable(&self) -> UnitsError {
        UnitsError::Unreadable(quoted(self.query))
    }

    fn number(&mut self) -> Result<Option<(bool, f64)>, UnitsError> {
        let length = number_length(self.rest, self.separators);
        if length == 0 {
            return Ok(None);
        }
        let (text, rest) = self.rest.split_at(length);
        let value = parse_number(text, self.separators).ok_or_else(|| self.unreadable())?;
        if !value.is_finite() {
            return Err(UnitsError::OutOfRange);
        }
        self.rest = rest.trim_start();
        Ok(Some((text.starts_with(['-', '−', '+']), value)))
    }

    /// The longest known unit at the cursor that ends at a boundary.
    fn unit(&mut self) -> Result<Choice, UnitsError> {
        let ends = self.rest.char_indices().skip(1).map(|(at, _)| at);
        let ends: Vec<usize> = ends
            .take_while(|at| *at <= words::LONGEST)
            .chain((self.rest.len() <= words::LONGEST).then_some(self.rest.len()))
            .filter(|at| is_boundary(self.rest, *at))
            .collect();
        for end in ends.into_iter().rev() {
            if let Some(choice) = words::lookup(&self.rest[..end]).and_then(Choice::new) {
                if self.broken_group(end) {
                    return Err(self.unreadable());
                }
                self.rest = self.rest[end..].trim_start();
                return Ok(choice);
            }
        }
        let stop = |c: char| c.is_whitespace() || c == '=' || c.is_ascii_digit();
        let word = self.rest.split(stop).next().unwrap_or("");
        Err(match word.is_empty() {
            true => self.unreadable(),
            false => UnitsError::UnknownUnit(quoted(word)),
        })
    }

    /// Where the apostrophe also groups digits, `1'00 m` is a mistyped number, not 1 ft + 0 m:
    /// digits right after the foot mark must be inches.
    fn broken_group(&self, end: usize) -> bool {
        let (word, after) = self.rest.split_at(end);
        if !(self.separators.groups_with_apostrophe() && matches!(word, "'" | "’"))
            || !after.starts_with(|c: char| c.is_ascii_digit())
        {
            return false;
        }
        let tail = after[number_length(after, self.separators)..].trim_start();
        !(tail.starts_with(['"', '″', '”'])
            || tail.get(..2).is_some_and(|w| w.eq_ignore_ascii_case("in")))
    }

    /// Consumes `to`, `as`, `=` or `in` when a unit can follow.
    fn keyword(&mut self) -> bool {
        if let Some(rest) = self.rest.strip_prefix('=') {
            self.rest = rest.trim_start();
            return true;
        }
        let Some((word, rest)) = self.rest.split_once(char::is_whitespace) else {
            return false;
        };
        let keyword = ["to", "as", "in"]
            .iter()
            .any(|k| word.eq_ignore_ascii_case(k));
        if keyword {
            self.rest = rest.trim_start();
        }
        keyword
    }
}

/// Whether a unit word may end at byte `at` of `text`.
fn is_boundary(text: &str, at: usize) -> bool {
    let before = text[..at].chars().next_back();
    let Some(after) = text[at..].chars().next() else {
        return true;
    };
    let quote = |c: char| matches!(c, '\'' | '"' | '′' | '″' | '’' | '”');
    after.is_whitespace()
        || after == '='
        || before.is_some_and(quote)
        || quote(after)
        || (matches!(after, '0'..='9' | '.' | ',' | '+' | '-')
            && !before.is_some_and(|c| c.is_ascii_digit()))
}

/// Reads a query. An empty query is [`UnitsError::Unreadable`]; callers show nothing for it.
pub fn read_query(query: &str, separators: Separators) -> Result<Reading, UnitsError> {
    let mut parser = Parser {
        query,
        rest: query.trim(),
        separators,
    };
    if query.len() > LONGEST {
        return Err(parser.unreadable());
    }
    let mut parts = Vec::new();
    let mut negative = false;
    let mut target = None;
    while !parser.rest.is_empty() {
        if let Some((signed, value)) = parser.number()? {
            if parts.is_empty() {
                negative = value.is_sign_negative();
            } else if signed {
                return Err(parser.unreadable());
            }
            if parser.rest.is_empty() {
                return Err(match parts.is_empty() {
                    true => UnitsError::MissingUnit,
                    false => parser.unreadable(),
                });
            }
            parts.push((value.abs(), parser.unit()?));
            continue;
        }
        if parts.is_empty() {
            return Err(parser.unreadable());
        }
        // A last `in` with nothing after it is the inch to convert to: `10 ft in`.
        let inches = parser.rest.eq_ignore_ascii_case("in");
        if !inches && !parser.keyword() {
            return Err(parser.unreadable());
        }
        target = Some(parser.unit()?);
        if !parser.rest.is_empty() {
            return Err(parser.unreadable());
        }
    }
    let compound = parts.len() > 1;
    let fixed = |c: &Choice| matches!(c.unit.category, Category::Temperature | Category::Fuel);
    // A compound that mixes categories is left to `settle`, which says so.
    let one_kind = || {
        parts
            .iter()
            .all(|(_, c)| c.unit.category == parts[0].1.unit.category)
    };
    if parts.is_empty() || (compound && fixed(&parts[0].1) && one_kind()) {
        return Err(parser.unreadable());
    }
    Reading {
        negative,
        parts,
        target,
    }
    .settle()
}
