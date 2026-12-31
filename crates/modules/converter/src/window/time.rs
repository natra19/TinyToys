//! The Time tab: reads the inputs of the chosen sub-mode and writes the result list.

use std::rc::Rc;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use tt_core::settings::TimeMode;

use super::Run;

mod answer;
use crate::time::{
    Added, NumberUnit, Operation, Output, add_subtract, difference, duration, instant_outputs,
    read_instant,
};
use crate::ui::{ConverterWindow, ResultRow, TimeData};
use crate::{Answer, Choice, Pick, TimeError};

const NOT_AVAILABLE: &str = "Not available";
const WAITING: &str = "Not available until you choose a time.";
const ADD_UNITS: &str = "Units: y mo w d h m s";
const UNITS: [NumberUnit; 5] = [
    NumberUnit::Auto,
    NumberUnit::Seconds,
    NumberUnit::Millis,
    NumberUnit::Micros,
    NumberUnit::Nanos,
];

/// What one reading of the inputs shows.
enum Shown {
    /// Nothing typed yet: what to type.
    Empty(&'static str, &'static str),
    Results {
        line: String,
        outputs: Vec<Output>,
    },
    Question(Box<Choice>),
    Failed(TimeError),
}

#[derive(Default)]
pub(super) struct Time {
    number_unit: NumberUnit,
    subtract: bool,
    /// Answers to the clock-change question, one per input that can ask.
    picks: [Option<Pick>; 2],
    /// The texts the picks answer.
    asked: [String; 2],
    /// When `now` was typed.
    typed_at: Option<Timestamp>,
    question: Option<Choice>,
    values: Vec<String>,
    /// A relative time is in the list.
    relative: bool,
}

impl Time {
    pub(super) fn follows_clock(&self) -> bool {
        self.relative
    }

    /// Another sub-mode: its answers start over.
    pub(super) fn restart(&mut self) {
        self.picks = [None, None];
        self.asked = Default::default();
    }

    pub(super) fn render(
        &mut self,
        ui: &ConverterWindow,
        mode: TimeMode,
        now: Timestamp,
        local: &TimeZone,
    ) {
        let data = ui.global::<TimeData<'_>>();
        let shown = match mode {
            TimeMode::Instant => self.instant(&data, now, local),
            TimeMode::Duration => self.duration(&data),
            TimeMode::Difference => self.difference(&data, local),
            TimeMode::Add => self.add(&data, local),
        };
        let input = data.get_instant();
        data.set_show_units(is_number(&input));
        self.show(&data, mode, shown, now, local);
    }

    /// Drops the answer for an input whose text changed.
    fn forget_changed(&mut self, texts: [&str; 2]) {
        for (at, text) in texts.into_iter().enumerate() {
            if self.asked[at] != text {
                self.asked[at] = text.to_owned();
                self.picks[at] = None;
            }
        }
    }

    fn instant(&mut self, data: &TimeData<'_>, now: Timestamp, local: &TimeZone) -> Shown {
        let input = data.get_instant();
        if self.asked[0] != input.as_str() {
            self.typed_at = Some(now);
        }
        self.forget_changed([&input, ""]);
        if input.trim().is_empty() {
            return Shown::Empty("", "Type a Unix time or a date to convert it.");
        }
        let typed_at = self.typed_at.unwrap_or(now);
        let unit = self.number_unit;
        match read_instant(&input, unit, self.picks[0], typed_at, local) {
            Ok(Answer::Ready(reading)) => Shown::Results {
                line: format!("Read as: {}", reading.read_as),
                outputs: instant_outputs(reading.instant, local, now),
            },
            Ok(Answer::Choose(choice)) => Shown::Question(Box::new(choice)),
            Err(reason) => Shown::Failed(reason),
        }
    }

    fn duration(&mut self, data: &TimeData<'_>) -> Shown {
        let input = data.get_duration();
        if input.trim().is_empty() {
            return Shown::Empty("", "Type a duration, for example 90m.");
        }
        match duration(&input) {
            Ok(outputs) => Shown::Results {
                line: format!("Read as: {}", outputs[0].value),
                outputs,
            },
            Err(reason) => Shown::Failed(reason),
        }
    }

    fn difference(&mut self, data: &TimeData<'_>, local: &TimeZone) -> Shown {
        let (from, to) = (data.get_diff_from(), data.get_diff_to());
        self.forget_changed([&from, &to]);
        if from.trim().is_empty() || to.trim().is_empty() {
            return Shown::Empty("", "Enter two dates.");
        }
        match difference(&from, &to, self.picks, local) {
            Ok(Answer::Ready(found)) => Shown::Results {
                line: found.note.unwrap_or("").to_owned(),
                outputs: found.outputs,
            },
            Ok(Answer::Choose(choice)) => Shown::Question(Box::new(choice)),
            Err(reason) => Shown::Failed(reason),
        }
    }

    fn add(&mut self, data: &TimeData<'_>, local: &TimeZone) -> Shown {
        let (start, amount) = (data.get_add_start(), data.get_add_amount());
        if start.trim().is_empty() || amount.trim().is_empty() {
            return Shown::Empty(ADD_UNITS, "Enter a start date and an amount.");
        }
        let operation = match self.subtract {
            false => Operation::Add,
            true => Operation::Subtract,
        };
        match add_subtract(&start, operation, &amount, local) {
            Ok(Added { notes, outputs }) => Shown::Results {
                line: match notes.is_empty() {
                    true => ADD_UNITS.to_owned(),
                    false => notes.join(" "),
                },
                outputs,
            },
            Err(reason) => Shown::Failed(reason),
        }
    }

    fn show(
        &mut self,
        data: &TimeData<'_>,
        mode: TimeMode,
        shown: Shown,
        now: Timestamp,
        local: &TimeZone,
    ) {
        let (mut line, mut error, mut empty) = (String::new(), false, "");
        let mut outputs = Vec::new();
        self.question = None;
        match shown {
            Shown::Empty(hint, text) => (line, empty) = (hint.to_owned(), text),
            Shown::Results {
                line: found,
                outputs: list,
            } => (line, outputs) = (found, list),
            Shown::Question(choice) => {
                empty = WAITING;
                self.question = Some(*choice);
            }
            Shown::Failed(reason) => {
                (line, error, empty) = (reason.to_string(), true, NOT_AVAILABLE);
            }
        }
        let split = match mode {
            TimeMode::Instant => answer::people_first(&mut outputs),
            _ => 0,
        };
        let answer = answer::Focal::of(mode, &line, &outputs, now, local);
        self.relative = !answer.relative.is_empty();
        self.values = outputs.iter().map(|o| o.value.clone()).collect();
        let rows: Vec<ResultRow> = outputs
            .into_iter()
            .map(|output| ResultRow {
                id: format!("time-out-{}", slug(output.label)).into(),
                label: output.label.into(),
                value: output.value.into(),
            })
            .collect();
        data.set_shown_line(answer.shown_line.into());
        data.set_day(answer.day.into());
        data.set_clock(answer.clock.into());
        data.set_relative(answer.relative.into());
        data.set_words(answer.words.into());
        data.set_split(split as i32);
        data.set_line(line.into());
        data.set_line_error(error);
        data.set_empty_text(empty.into());
        let (message, answers) = self.question.as_ref().map_or_else(
            || (String::new(), Vec::new()),
            |choice| {
                let labels = choice.options.iter();
                let labels = labels.map(|o| SharedString::from(o.label.as_str()));
                (choice.message.clone(), labels.collect())
            },
        );
        data.set_question(message.into());
        data.set_answers(ModelRc::new(VecModel::from(answers)));
        let count = rows.len() as i32;
        data.set_rows(ModelRc::from(Rc::new(VecModel::from(rows))));
        data.set_current(data.get_current().min(count - 1).max(0));
    }

    fn answer(&mut self, index: i32) {
        let Some(choice) = &self.question else {
            return;
        };
        let option = usize::try_from(index)
            .ok()
            .and_then(|at| choice.options.get(at));
        if let Some(option) = option
            && let Some(pick) = self.picks.get_mut(choice.field)
        {
            *pick = Some(option.pick);
        }
    }
}

/// Only a number has a unit to choose.
fn is_number(input: &str) -> bool {
    let input = input.trim();
    let digits = input.trim_start_matches(['-', '−', '+']);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// `ISO 8601 UTC` as `iso-8601-utc`.
fn slug(label: &str) -> String {
    label.to_lowercase().replace(' ', "-")
}

pub(super) fn wire(ui: &ConverterWindow, run: &Run) {
    let data = ui.global::<TimeData<'_>>();
    let r = run.clone();
    data.on_mode_requested(move |mode, on_control| {
        r.run(|w| w.set_mode(mode, on_control));
    });
    let r = run.clone();
    data.on_edited(move || {
        r.run(|w| {
            w.ui.global::<TimeData<'_>>().set_current(0);
            w.render_time();
            w.retime();
        });
    });
    let r = run.clone();
    data.on_set_now(move || {
        r.run(|w| {
            // typed again: captured again
            w.time.borrow_mut().restart();
            w.ui.global::<TimeData<'_>>().set_instant("now".into());
            w.render_time();
            w.retime();
        });
    });
    let r = run.clone();
    data.on_unit_requested(move |index| {
        r.run(|w| {
            let unit = usize::try_from(index).ok().and_then(|at| UNITS.get(at));
            if let Some(&unit) = unit {
                w.time.borrow_mut().number_unit = unit;
                w.ui.global::<TimeData<'_>>().set_number_unit(index);
                w.render_time();
                w.retime();
            }
        });
    });
    let r = run.clone();
    data.on_sign_requested(move |index| {
        r.run(|w| {
            w.time.borrow_mut().subtract = index == 1;
            w.ui.global::<TimeData<'_>>().set_sign(index);
            w.render_time();
        });
    });
    let r = run.clone();
    data.on_answer(move |index| {
        r.run(|w| {
            w.time.borrow_mut().answer(index);
            w.render_time();
            w.retime();
            w.focus_results();
        });
    });
    let r = run.clone();
    data.on_copy(move |index| {
        r.run(|w| {
            let value = usize::try_from(index)
                .ok()
                .and_then(|at| w.time.borrow().values.get(at).cloned());
            if let Some(value) = value {
                w.copy(value);
            }
        });
    });
}
