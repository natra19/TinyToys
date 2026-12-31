//! The Units tab. One input takes natural text or a number in the From unit; the result field
//! is editable too. The one used last is the source and only the other side is written, so what
//! is typed is never overwritten. Code sets the input's text only when a unit or category is
//! chosen, on swap and when the result is edited: an input method may be composing in it.

use std::collections::BTreeMap;

use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tt_core::settings;
use tt_core::units::{
    Alternative, Answer, Category, Separators, Slot, Unit, common_conversions, convert,
    format_value, target_for, without_noise,
};

use crate::ui::{ConverterWindow, UnitTile, UnitsData};

mod read;
mod wire;

pub(super) use wire::wire;

const NOT_AVAILABLE: &str = "Not available";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Input,
    Result,
}

pub(super) struct Units {
    separators: Separators,
    category: Category,
    from: &'static Unit,
    to: &'static Unit,
    /// The last From and To of each category.
    pairs: BTreeMap<String, [String; 2]>,
    source: Source,
    /// The `Use …` buttons pressed for the current text.
    chosen: Vec<Alternative>,
    alternatives: Vec<Alternative>,
    answer: Option<Answer>,
    common: Vec<Option<Answer>>,
    /// The number behind the input's text where the app wrote it: the text is rounded.
    held: Option<(SharedString, f64)>,
    /// What was read when the input holds units.
    typed: Option<read::Typed>,
    /// The number read from the source.
    source_value: Option<f64>,
}

impl Units {
    pub(super) fn new(stored: &settings::Converter, separators: Separators) -> Self {
        let pairs = stored.units.clone();
        let (from, to) = pair(&pairs, stored.category);
        Self {
            separators,
            category: stored.category,
            from,
            to,
            pairs,
            source: Source::Input,
            chosen: Vec::new(),
            alternatives: Vec::new(),
            answer: None,
            common: Vec::new(),
            held: None,
            typed: None,
            source_value: None,
        }
    }

    pub(super) fn category(&self) -> Category {
        self.category
    }

    pub(super) fn pairs(&self) -> &BTreeMap<String, [String; 2]> {
        &self.pairs
    }

    fn input_edited(&mut self, ui: &ConverterWindow) {
        self.source = Source::Input;
        self.chosen.clear();
        self.held = None;
        self.render(ui, true);
    }

    /// The input takes the keyboard back: what it holds is the source again.
    fn input_focused(&mut self, ui: &ConverterWindow) {
        let text = ui.global::<UnitsData<'_>>().get_query();
        if self.source == Source::Result && !text.trim().is_empty() {
            self.source = Source::Input;
            self.render(ui, false);
        }
    }

    fn result_edited(&mut self, ui: &ConverterWindow) {
        self.source = Source::Result;
        self.chosen.clear();
        self.held = None;
        self.render(ui, false);
    }

    /// Writes a number into the input, keeping the exact value behind its text.
    fn set_input(&mut self, ui: &ConverterWindow, text: String, value: f64) {
        let text = SharedString::from(text);
        self.held = Some((text.clone(), value));
        self.chosen.clear();
        ui.global::<UnitsData<'_>>().set_query(text);
    }

    fn set_category(&mut self, ui: &ConverterWindow, index: i32) {
        let Some(&category) = usize::try_from(index)
            .ok()
            .and_then(|at| Category::ALL.get(at))
        else {
            return;
        };
        let (from, _) = category.default_pair();
        let last = self.pairs.get(category.id());
        let last = last
            .and_then(|[_, to]| Unit::by_id(to))
            .filter(|to| to.id != from.id);
        self.category = category;
        self.from = from;
        self.to = target_for(from, last);
        self.source = Source::Input;
        self.set_input(ui, "1".to_owned(), 1.0);
        self.render(ui, false);
    }

    fn unit_at(&self, index: i32) -> Option<&'static Unit> {
        let at = usize::try_from(index).ok()?;
        self.category.units().nth(at)
    }

    /// Typed units become the number they add up to, read in the chosen unit.
    fn set_from_unit(&mut self, ui: &ConverterWindow, index: i32) {
        let compound = self.typed.as_ref().is_some_and(|t| t.label.is_some());
        // the first entry of a compound only says what is typed
        let Some(unit) = self.unit_at(index - i32::from(compound)) else {
            return;
        };
        if !compound && unit.id == self.from.id {
            return;
        }
        if let Some(value) = self.typed.as_ref().map(|t| t.value) {
            self.set_input(ui, format_value(value, self.separators), value);
        }
        self.from = unit;
        self.remember();
        self.render(ui, false);
    }

    fn set_to_unit(&mut self, ui: &ConverterWindow, index: i32) {
        let Some(unit) = self.unit_at(index) else {
            return;
        };
        if unit.id == self.to.id {
            return;
        }
        if self.typed.as_ref().is_some_and(|t| t.target) {
            self.drop_target(ui);
        }
        self.to = unit;
        self.remember();
        self.render(ui, false);
    }

    /// Takes `to <unit>` out of the input; where the rest would read differently without it,
    /// the input becomes the number.
    fn drop_target(&mut self, ui: &ConverterWindow) {
        self.chosen.retain(|a| a.slot != Slot::Target);
        let query = ui.global::<UnitsData<'_>>().get_query();
        match read::without_target(&query, &self.chosen, self.separators) {
            Some(rest) => {
                self.held = None;
                ui.global::<UnitsData<'_>>().set_query(rest.into());
            }
            None => {
                if let Some(value) = self.typed.as_ref().map(|t| t.value) {
                    self.set_input(ui, format_value(value, self.separators), value);
                }
            }
        }
    }

    /// Exchanges the units; the old result becomes the input, as a plain number.
    fn swap(&mut self, ui: &ConverterWindow) {
        // the number on the result side, which is in the old To unit
        let old = match self.source {
            Source::Input => self.answer.map(|answer| answer.value),
            Source::Result => self.answer.and(self.source_value),
        };
        std::mem::swap(&mut self.from, &mut self.to);
        self.source = Source::Input;
        if let Some(value) = old
            && let Ok(same) = convert(value, self.from, self.from)
        {
            self.set_input(ui, same.copy_text(self.separators), without_noise(value));
        }
        self.remember();
        self.render(ui, false);
    }

    fn use_alternative(&mut self, ui: &ConverterWindow, index: i32) {
        let alternative = usize::try_from(index)
            .ok()
            .and_then(|at| self.alternatives.get(at));
        if let Some(&alternative) = alternative {
            self.chosen.push(alternative);
            self.render(ui, true);
        }
    }

    fn result_text(&self, with_unit: bool) -> Option<String> {
        let answer = self.answer?;
        Some(if with_unit {
            answer.copy_with_unit(self.separators)
        } else {
            answer.copy_text(self.separators)
        })
    }

    fn common_text(&self, index: i32) -> Option<String> {
        let at = usize::try_from(index).ok()?;
        let answer = self.common.get(at).copied().flatten()?;
        Some(answer.copy_text(self.separators))
    }

    fn remember(&mut self) {
        let pair = [self.from.id.to_owned(), self.to.id.to_owned()];
        self.pairs.insert(self.category.id().to_owned(), pair);
    }

    /// `retarget`: the text changed, so a To unit it does not name is chosen again.
    pub(super) fn render(&mut self, ui: &ConverterWindow, retarget: bool) {
        let data = ui.global::<UnitsData<'_>>();
        let outcome = match self.source {
            Source::Input => self.read_input(&data, retarget),
            Source::Result => self.read_result(&data),
        };
        self.answer = outcome.answer;
        self.alternatives = outcome.alternatives;
        self.typed = outcome.typed;
        self.source_value = outcome.value.map(|(value, _)| value);
        if self.answer.is_some() {
            self.remember();
        }
        data.set_read_as(outcome.read_as.into());
        data.set_read_as_error(outcome.error);
        let note = self.answer.and_then(|answer| answer.note());
        data.set_note(note.unwrap_or("").into());
        data.set_can_copy(self.answer.is_some());
        let labels = self.alternatives.iter();
        data.set_alternatives(model(
            labels.map(|a| format!("Use {}", a.label).into()).collect(),
        ));
        data.set_show_common(!self.typed.as_ref().is_some_and(|t| t.target));
        self.render_common(&data, outcome.value);
        self.render_selects(&data);
    }

    fn render_common(&mut self, data: &UnitsData<'_>, value: Option<(f64, &'static Unit)>) {
        let conversions =
            value.map_or_else(Vec::new, |(value, from)| common_conversions(value, from));
        self.common = conversions.iter().map(|(_, r)| r.clone().ok()).collect();
        let tiles = conversions
            .into_iter()
            .map(|(unit, result)| {
                let (value, name, spoken) = match result {
                    Ok(answer) => {
                        let value = format!("{} {}", answer.shown(self.separators), unit.symbol);
                        (value.clone(), unit.name.to_owned(), value)
                    }
                    Err(reason) => (
                        NOT_AVAILABLE.to_owned(),
                        format!("{}: {reason}", unit.name),
                        format!("{NOT_AVAILABLE}: {reason}"),
                    ),
                };
                UnitTile {
                    value: value.into(),
                    name: name.into(),
                    label: format!("{} {spoken}", unit.name).into(),
                    id: format!("common-{}", unit.id).into(),
                }
            })
            .collect::<Vec<_>>();
        let count = tiles.len() as i32;
        data.set_common(model(tiles));
        data.set_common_current(data.get_common_current().min(count - 1).max(0));
    }

    fn render_selects(&self, data: &UnitsData<'_>) {
        data.set_categories(model(
            Category::ALL.map(|c| SharedString::from(c.name())).to_vec(),
        ));
        let category = Category::ALL.iter().position(|&c| c == self.category);
        data.set_category(category.unwrap_or(0) as i32);
        let units: Vec<&Unit> = self.category.units().collect();
        let index = |of: &Unit| units.iter().position(|u| u.id == of.id).unwrap_or(0) as i32;
        let names: Vec<SharedString> = units
            .iter()
            .map(|u| format!("{} · {}", u.symbol, u.name).into())
            .collect();
        match self.typed.as_ref().and_then(|t| t.label.as_deref()) {
            Some(label) => {
                let mut from = vec![SharedString::from(label)];
                from.extend(names.iter().cloned());
                data.set_from_units(model(from));
                data.set_from_unit(0);
            }
            None => {
                data.set_from_units(model(names.clone()));
                data.set_from_unit(index(self.from));
            }
        }
        data.set_units(model(names));
        data.set_to_unit(index(self.to));
    }
}

/// The stored pair of a category, else its default.
fn pair(
    pairs: &BTreeMap<String, [String; 2]>,
    category: Category,
) -> (&'static Unit, &'static Unit) {
    pairs
        .get(category.id())
        .and_then(|[from, to]| Unit::by_id(from).zip(Unit::by_id(to)))
        .filter(|(from, to)| from.category == category && to.category == category)
        .unwrap_or_else(|| category.default_pair())
}

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
