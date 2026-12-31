//! Undo history as differences, so that a large note does not cost a copy per step.

use std::collections::VecDeque;

pub(super) const MAX_STEPS: usize = 200;
/// Text kept by all steps together. The newest step is always kept.
pub(super) const MAX_BYTES: usize = 4 << 20;
/// A longer insertion reported by the text field is not typing.
const MAX_TYPED_BYTES: usize = 64;

/// At `at`, `removed` was replaced by `inserted`.
pub(super) struct Edit {
    pub at: usize,
    pub removed: String,
    pub inserted: String,
    /// Selections as (anchor, cursor).
    pub before: (usize, usize),
    pub after: (usize, usize),
}

impl Edit {
    /// The difference of two texts. The text after the new cursor is taken as unchanged first,
    /// so that typing a repeated letter is placed where the caret is.
    pub fn between(old: &str, new: &str, before: (usize, usize), after: (usize, usize)) -> Edit {
        let (a, b) = (old.as_bytes(), new.as_bytes());
        let tail = new.len() - after.1.min(new.len());
        let mut suffix = a
            .iter()
            .rev()
            .zip(b.iter().rev())
            .take(tail)
            .take_while(|(x, y)| x == y)
            .count();
        while !old.is_char_boundary(old.len() - suffix) {
            suffix -= 1;
        }
        let mut prefix = a
            .iter()
            .zip(b)
            .take(a.len().min(b.len()) - suffix)
            .take_while(|(x, y)| x == y)
            .count();
        while !old.is_char_boundary(prefix) || !new.is_char_boundary(prefix) {
            prefix -= 1;
        }
        Edit {
            at: prefix,
            removed: old[prefix..old.len() - suffix].to_owned(),
            inserted: new[prefix..new.len() - suffix].to_owned(),
            before,
            after,
        }
    }

    pub fn redo(&self, text: &mut String) {
        text.replace_range(self.at..self.at + self.removed.len(), &self.inserted);
    }

    fn undo(&self, text: &mut String) {
        text.replace_range(self.at..self.at + self.inserted.len(), &self.removed);
    }

    fn bytes(&self) -> usize {
        self.removed.len() + self.inserted.len()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Typing,
    Deleting,
    Single,
}

#[derive(Default)]
pub(super) struct History {
    done: VecDeque<(Kind, Edit)>,
    undone: Vec<(Kind, Edit)>,
    bytes: usize,
    /// The newest step takes no more typing.
    sealed: bool,
}

impl History {
    pub fn seal(&mut self) {
        self.sealed = true;
    }

    /// A step of its own.
    pub fn single(&mut self, edit: Edit) {
        self.push(Kind::Single, edit);
        self.sealed = true;
    }

    /// An edit made in the text field: joins the newest step where that reads as one action.
    pub fn typed(&mut self, edit: Edit) {
        let line_break = edit.inserted.contains('\n');
        let kind = if line_break || edit.inserted.len() > MAX_TYPED_BYTES {
            Kind::Single
        } else if edit.inserted.is_empty() {
            Kind::Deleting
        } else {
            Kind::Typing
        };
        if !self.sealed && self.join(kind, &edit) {
            return;
        }
        self.push(kind, edit);
        self.sealed = kind == Kind::Single;
    }

    fn join(&mut self, kind: Kind, new: &Edit) -> bool {
        let Some((top_kind, top)) = self.done.back_mut() else {
            return false;
        };
        let old_bytes = top.bytes();
        match (*top_kind, kind) {
            // More of the word, or a correction inside it (input methods rewrite letters).
            (Kind::Typing, Kind::Typing | Kind::Deleting) => {
                let end = top.at + top.inserted.len();
                if new.at < top.at || new.at + new.removed.len() > end {
                    return false;
                }
                let next_word = new.removed.is_empty()
                    && new.at == end
                    && top.inserted.ends_with(char::is_whitespace)
                    && !new.inserted.starts_with(char::is_whitespace);
                if next_word {
                    return false;
                }
                let from = new.at - top.at;
                top.inserted
                    .replace_range(from..from + new.removed.len(), &new.inserted);
            }
            (Kind::Deleting, Kind::Deleting) if new.at + new.removed.len() == top.at => {
                top.at = new.at;
                top.removed.insert_str(0, &new.removed);
            }
            (Kind::Deleting, Kind::Deleting) if new.at == top.at => {
                top.removed.push_str(&new.removed);
            }
            _ => return false,
        }
        top.after = new.after;
        self.bytes = self.bytes - old_bytes + top.bytes();
        // Typed and erased again: nothing to undo.
        if top.bytes() == 0 {
            self.done.pop_back();
            self.sealed = true;
        }
        self.undone.clear();
        self.trim();
        true
    }

    fn push(&mut self, kind: Kind, edit: Edit) {
        self.undone.clear();
        self.bytes += edit.bytes();
        self.done.push_back((kind, edit));
        self.trim();
    }

    fn trim(&mut self) {
        while self.done.len() > MAX_STEPS || (self.bytes > MAX_BYTES && self.done.len() > 1) {
            if let Some((_, old)) = self.done.pop_front() {
                self.bytes -= old.bytes();
            }
        }
    }

    /// The selection to restore.
    pub fn undo(&mut self, text: &mut String) -> Option<(usize, usize)> {
        let (kind, edit) = self.done.pop_back()?;
        edit.undo(text);
        self.bytes -= edit.bytes();
        let selection = edit.before;
        self.undone.push((kind, edit));
        self.sealed = true;
        Some(selection)
    }

    pub fn redo(&mut self, text: &mut String) -> Option<(usize, usize)> {
        let (kind, edit) = self.undone.pop()?;
        edit.redo(text);
        self.bytes += edit.bytes();
        let selection = edit.after;
        self.done.push_back((kind, edit));
        self.sealed = true;
        Some(selection)
    }
}
