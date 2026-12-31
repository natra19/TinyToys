//! What the toolbars choose. All but "Compare as JSON" is remembered.

use tt_core::settings::CompareFormat;

use super::Compare;
use crate::diff::{DiffView, Options, Whitespace};

const VIEWS: [DiffView; 2] = [DiffView::SideBySide, DiffView::Unified];
const WHITESPACE: [Whitespace; 3] = [Whitespace::Keep, Whitespace::Trailing, Whitespace::All];

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Choices {
    pub(super) view: DiffView,
    pub(super) whitespace: Whitespace,
    pub(super) ignore_case: bool,
    pub(super) ignore_eol: bool,
    pub(super) collapse: bool,
    pub(super) as_json: bool,
}

impl Choices {
    pub(super) fn of(stored: &CompareFormat) -> Self {
        Self {
            view: stored.diff_view,
            whitespace: stored.whitespace,
            ignore_case: stored.ignore_case,
            ignore_eol: stored.ignore_line_endings,
            collapse: stored.collapse_unchanged,
            as_json: false,
        }
    }

    pub(super) fn options(self) -> Options {
        Options {
            whitespace: self.whitespace,
            ignore_case: self.ignore_case,
            ignore_line_endings: self.ignore_eol,
            as_json: self.as_json,
        }
    }

    /// `Changed: ...` while anything differs from how it comes, else empty.
    pub(super) fn changed_text(self) -> String {
        let mut changed = Vec::new();
        if self.as_json {
            changed.push("Compare as JSON");
        }
        if self.ignore_case {
            changed.push("Ignore case");
        }
        if !self.ignore_eol {
            changed.push("Ignore line endings off");
        }
        if !self.collapse {
            changed.push("Collapse unchanged off");
        }
        match self.whitespace {
            Whitespace::Keep => {}
            Whitespace::Trailing => changed.push("Whitespace: ignore trailing"),
            Whitespace::All => changed.push("Whitespace: ignore all"),
        }
        if changed.is_empty() {
            String::new()
        } else {
            format!("Changed: {}", changed.join(", "))
        }
    }

    pub(super) fn view_index(self) -> i32 {
        VIEWS.iter().position(|&v| v == self.view).unwrap_or(0) as i32
    }

    pub(super) fn whitespace_index(self) -> i32 {
        WHITESPACE
            .iter()
            .position(|&w| w == self.whitespace)
            .unwrap_or(0) as i32
    }
}

fn pick<T: Copy>(all: &[T], index: i32) -> Option<T> {
    usize::try_from(index)
        .ok()
        .and_then(|i| all.get(i).copied())
}

impl Compare {
    /// Takes new choices: rows that are only laid out differently are rebuilt, anything that
    /// changes what counts as equal is compared again.
    fn choose(&self, edit: impl FnOnce(&mut Choices)) {
        let (old, new) = {
            let mut state = self.state.borrow_mut();
            let old = state.choices;
            edit(&mut state.choices);
            (old, state.choices)
        };
        if old.options() != new.options() {
            self.outdated();
        } else if old != new && self.state.borrow().pending.is_none() {
            self.show_rows();
        }
        self.render();
    }

    pub(super) fn set_as_json(&self, on: bool) {
        self.choose(|c| c.as_json = on);
    }

    pub(super) fn choose_view(&self, index: i32) {
        let Some(view) = pick(&VIEWS, index) else {
            return;
        };
        self.shell.remember(move |s| s.diff_view = view);
        self.choose(|c| c.view = view);
    }

    pub(super) fn choose_whitespace(&self, index: i32) {
        let Some(whitespace) = pick(&WHITESPACE, index) else {
            return;
        };
        self.shell.remember(move |s| s.whitespace = whitespace);
        self.choose(|c| c.whitespace = whitespace);
    }

    pub(super) fn set_ignore_case(&self, on: bool) {
        self.shell.remember(move |s| s.ignore_case = on);
        self.choose(|c| c.ignore_case = on);
    }

    pub(super) fn set_ignore_eol(&self, on: bool) {
        self.shell.remember(move |s| s.ignore_line_endings = on);
        self.choose(|c| c.ignore_eol = on);
    }

    pub(super) fn set_collapse(&self, on: bool) {
        self.shell.remember(move |s| s.collapse_unchanged = on);
        self.choose(|c| c.collapse = on);
    }

    pub(crate) fn settings_changed(&self, stored: &CompareFormat) {
        let next = Choices::of(stored);
        self.choose(|c| {
            *c = Choices {
                as_json: c.as_json,
                ..next
            };
        });
    }
}
