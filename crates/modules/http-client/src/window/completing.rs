//! The variables offered while `{{` is typed into a field.

use super::Inner;
use crate::environments::complete::{self, Entry};

/// The open list of one field.
pub(crate) struct Completion {
    pub(crate) key: String,
    /// The field's whole value, and the bytes of the open `{{` and of the caret.
    text: String,
    start: usize,
    caret: usize,
    pub(crate) entries: Vec<Entry>,
    pub(crate) at: usize,
}

impl Inner {
    /// The field `key` was typed into, or its caret moved while the list is open.
    pub(crate) fn complete(&self, key: &str, value: &str, caret: i32, typed: bool) {
        let open = self
            .state
            .borrow()
            .completion
            .as_ref()
            .is_some_and(|c| c.key == key);
        if !typed && !open {
            return;
        }
        let caret = usize::try_from(caret).unwrap_or(0);
        let found = complete::takes_variables(key)
            .then(|| complete::open_at(value, caret))
            .flatten();
        let next = found.map(|found| {
            let entries = complete::entries(&self.scope(), found.partial);
            (found.start, found.partial.is_empty(), entries)
        });
        let was_open = open;
        {
            let mut state = self.state.borrow_mut();
            let at = match (&state.completion, &next) {
                // the highlight stays while the list does
                (Some(before), Some((_, _, entries))) if before.key == key => before
                    .entries
                    .get(before.at)
                    .and_then(|held| entries.iter().position(|e| e == held))
                    .unwrap_or(0),
                _ => 0,
            };
            state.completion = next
                // with nothing typed and nothing to offer it says how to begin
                .filter(|(_, empty, entries)| *empty || !entries.is_empty())
                .map(|(start, _, entries)| Completion {
                    key: key.to_owned(),
                    text: value.to_owned(),
                    start,
                    caret,
                    entries,
                    at,
                });
        }
        if was_open || self.state.borrow().completion.is_some() {
            let data = slint::ComponentHandle::global::<crate::ui::HttpData<'_>>(&self.ui);
            self.sync_completion(&data, &self.state.borrow());
        }
    }

    /// `comp-move`, `comp-pick` and `comp-close` of the list.
    pub(super) fn act_on_completion(&self, name: &str, index: i32) -> bool {
        match name {
            "comp-move" => {
                if let Some(open) = &mut self.state.borrow_mut().completion {
                    let count = i32::try_from(open.entries.len()).unwrap_or(0);
                    let at = i32::try_from(open.at).unwrap_or(0);
                    if count > 0 {
                        open.at = usize::try_from((at + index).rem_euclid(count)).unwrap_or(0);
                    }
                }
            }
            "comp-pick" => self.pick_completion(usize::try_from(index).unwrap_or(0)),
            "comp-close" => self.state.borrow_mut().completion = None,
            _ => return false,
        }
        true
    }

    fn pick_completion(&self, at: usize) {
        let Some(mut open) = self.state.borrow_mut().completion.take() else {
            return;
        };
        if at >= open.entries.len() {
            return;
        }
        let (name, create) = match open.entries.swap_remove(at) {
            Entry::Variable { name, .. } => (name, false),
            Entry::Create(name) => (name, true),
        };
        let (text, caret) = complete::insert(&open.text, open.start, open.caret, &name);
        self.answer_paste(&open.key, &text, caret);
        if create {
            self.open_define(Some(name));
        }
    }
}
