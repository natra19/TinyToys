//! Pushes the state of the tab into `CompareData`.

use slint::ComponentHandle;
use tt_core::settings::CompareTab;

use super::{Compare, Outcome, Stage, State};
use crate::diff::{APPROXIMATE, DiffError};
use crate::ui::CompareData;

const BOTH_EMPTY: &str = "Add text on both sides to compare.";
const NOT_COMPARED: &str = "Ctrl+Enter compares.";
const WORKING: &str = "Working…";
const CANCELLED: &str = "Cancelled.";
const CRASHED: &str = "Couldn't process this text.";
const AS_JSON: &str = "Compared as JSON: keys sorted, comments dropped.";

/// The kind and the text of the status line.
fn status(state: &State, working: bool, empty: bool) -> (i32, String) {
    if working {
        return (0, WORKING.into());
    }
    match &state.outcome {
        Outcome::Ready(done) => match done.comparison.equality_message() {
            Some(message) => (1, message.into()),
            None => (0, done.comparison.status()),
        },
        Outcome::Failed(error) => (2, error.to_string()),
        Outcome::Crashed => (2, CRASHED.into()),
        Outcome::Cancelled => (0, CANCELLED.into()),
        Outcome::None if empty => (0, BOTH_EMPTY.into()),
        Outcome::None => (0, NOT_COMPARED.into()),
    }
}

fn note(state: &State) -> String {
    let Outcome::Ready(done) = &state.outcome else {
        return String::new();
    };
    let comparison = &done.comparison;
    let mut notes = Vec::new();
    if comparison.is_json() {
        notes.push(AS_JSON.to_owned());
        notes.extend(comparison.duplicate_note());
    }
    if comparison.is_approximate() {
        notes.push(APPROXIMATE.to_owned());
    }
    notes.join(" ")
}

/// How many changes, and the lines added and removed, as the block shows them.
struct Counts {
    count: String,
    word: &'static str,
    added: String,
    removed: String,
}

fn counts(state: &State, working: bool) -> Counts {
    let comparison = match &state.outcome {
        Outcome::Ready(done) if !working && done.comparison.change_count() > 0 => &done.comparison,
        _ => {
            return Counts {
                count: String::new(),
                word: "",
                added: String::new(),
                removed: String::new(),
            };
        }
    };
    let count = comparison.change_count();
    Counts {
        count: count.to_string(),
        word: if count == 1 { "change" } else { "changes" },
        added: format!("+{} added", comparison.added()),
        removed: format!("−{} removed", comparison.removed()),
    }
}

impl Compare {
    pub(super) fn render(&self) {
        let Some(ui) = self.shell.ui.upgrade() else {
            return;
        };
        let data = ui.global::<CompareData<'_>>();
        let empty = self.left.len() == 0 && self.right.len() == 0;
        let changes = self.changes();
        let working = self.shell.working(CompareTab::Compare);
        let state = self.state.borrow();
        let (kind, text) = status(&state, working, empty);
        data.set_stage(i32::from(state.stage == Stage::Result));
        data.set_compare_enabled(!empty);
        data.set_swap_enabled(!empty);
        data.set_as_json(state.choices.as_json);
        data.set_view(state.choices.view_index());
        data.set_whitespace(state.choices.whitespace_index());
        data.set_ignore_case(state.choices.ignore_case);
        data.set_ignore_eol(state.choices.ignore_eol);
        data.set_collapse(state.choices.collapse);
        data.set_can_step(changes > 0);
        data.set_note(note(&state).into());
        data.set_status_kind(kind);
        data.set_status(text.into());
        let counts = counts(&state, working);
        data.set_count(counts.count.into());
        data.set_count_word(counts.word.into());
        data.set_added(counts.added.into());
        data.set_removed(counts.removed.into());
        data.set_options_changed(state.choices.changed_text().into());
        data.set_change(if changes > 0 && !working {
            format!("Change {} of {changes}", state.change + 1).into()
        } else {
            "".into()
        });
        data.set_can_go_to_error(
            !working && matches!(state.outcome, Outcome::Failed(DiffError::Json { .. })),
        );
        data.set_working(working);
    }
}
