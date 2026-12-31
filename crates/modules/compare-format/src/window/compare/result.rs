//! What a finished comparison shows, and moving between its changes.

use std::sync::Arc;

use super::compute::Done;
use super::source::{DiffSource, place};
use super::{Compare, Outcome, Stage};
use crate::diff::{DiffError, RowList, Side};
use crate::viewer::Content;

impl Compare {
    /// `None`: the job crashed.
    pub(super) fn apply(&self, done: Option<Result<Done, DiffError>>) {
        let focus = self
            .state
            .borrow_mut()
            .pending
            .take()
            .is_some_and(|p| p.focus);
        let outcome = match done {
            Some(Ok(done)) => Outcome::Ready(done),
            Some(Err(DiffError::Cancelled)) => Outcome::Cancelled,
            Some(Err(error)) => Outcome::Failed(error),
            None => Outcome::Crashed,
        };
        let ready = matches!(outcome, Outcome::Ready(_));
        if ready && focus {
            self.show_result(false);
            if !self.keyboard_stays()
                && let Some(ui) = self.shell.ui.upgrade()
            {
                ui.invoke_hold_keyboard();
            }
        }
        self.state.borrow_mut().change = 0;
        self.set_outcome(outcome);
        if ready {
            if focus && !self.keyboard_stays() {
                self.focus_diff();
            }
        } else if self.state.borrow().stage == Stage::Result {
            self.show_inputs();
        }
    }

    /// Shows a new outcome and frees the old one on the worker.
    pub(super) fn set_outcome(&self, outcome: Outcome) {
        // the viewer lets go of the old content first
        self.viewer.set_content(None);
        let old = std::mem::replace(&mut self.state.borrow_mut().outcome, outcome);
        self.show_rows();
        if let Outcome::Ready(done) = old {
            self.shell.jobs.discard((done.comparison, done.documents));
        }
        self.render();
    }

    /// The rows of the result in the chosen view, at the current change.
    pub(super) fn show_rows(&self) {
        let content = {
            let state = self.state.borrow();
            let Outcome::Ready(done) = &state.outcome else {
                return;
            };
            // with no change there is nothing to fold towards
            let collapse = state.choices.collapse && done.comparison.change_count() > 0;
            let rows = DiffSource::new(done.comparison.clone(), state.choices.view, collapse);
            let [left, right] = done.documents.clone();
            Content {
                documents: [Some(left), Some(right)],
                rows: Arc::new(rows),
            }
        };
        self.viewer.set_content(Some(content));
        self.reveal_change(false);
    }

    fn reveal_change(&self, jump: bool) {
        let change = self.state.borrow().change;
        let target = {
            let state = self.state.borrow();
            let Outcome::Ready(done) = &state.outcome else {
                return;
            };
            let list = RowList::new(done.comparison.clone(), state.choices.view, false);
            list.change_row(state.change)
                .and_then(|row| list.row(row))
                .and_then(place)
        };
        if let Some((side, line)) = target {
            self.viewer.reveal(side, line, 0);
            self.viewer.show_change(change, jump);
        }
    }

    /// A click on the change map, as a share of its height.
    pub(super) fn go_to_map(&self, share: f32) {
        if self.changes() == 0 {
            return;
        }
        if let Some(change) = self.viewer.change_at(share) {
            self.state.borrow_mut().change = change;
            self.reveal_change(true);
            self.render();
        }
    }

    /// The number of changes of a result that is current and in view.
    pub(super) fn changes(&self) -> usize {
        let state = self.state.borrow();
        match &state.outcome {
            Outcome::Ready(done) if state.stage == Stage::Result && state.pending.is_none() => {
                done.comparison.change_count()
            }
            _ => 0,
        }
    }

    /// The next (`1`) or previous (`-1`) change, wrapping around.
    pub(super) fn step(&self, by: i32) -> bool {
        let count = self.changes();
        if count == 0 {
            return false;
        }
        {
            let mut state = self.state.borrow_mut();
            let step = if by < 0 { count - 1 } else { 1 };
            state.change = (state.change + step) % count;
        }
        self.reveal_change(true);
        self.render();
        true
    }

    /// The caret goes to where the JSON of a side does not parse.
    pub(super) fn go_to_error(&self) -> bool {
        let at = match &self.state.borrow().outcome {
            Outcome::Failed(DiffError::Json { side, error }) => {
                Some((*side, error.at.line, error.at.column))
            }
            _ => None,
        };
        let Some((side, line, column)) = at else {
            return false;
        };
        let pane = match side {
            Side::Left => &self.left,
            Side::Right => &self.right,
        };
        pane.go_to(line, column);
        true
    }
}
