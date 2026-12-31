//! Undo and redo of the body editor. Slint drops its own history when the text is set from
//! outside, as the typing help does, so the steps are kept here as differences.

#[cfg(test)]
mod tests;

const MAX_STEPS: usize = 200;
/// Of the removed and inserted text of all steps.
const MAX_BYTES: usize = 2 * 1024 * 1024;

struct Step {
    at: usize,
    removed: String,
    inserted: String,
    /// Typed letter by letter: the next one may join it.
    typing: bool,
}

/// The history of one editor.
pub(crate) struct History {
    text: String,
    done: Vec<Step>,
    undone: Vec<Step>,
}

fn difference(before: &str, after: &str) -> Option<Step> {
    if before == after {
        return None;
    }
    let mut start = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(start) || !after.is_char_boundary(start) {
        start -= 1;
    }
    let limit = before.len().min(after.len()) - start;
    let mut end = before
        .bytes()
        .rev()
        .zip(after.bytes().rev())
        .take(limit)
        .take_while(|(a, b)| a == b)
        .count();
    while !before.is_char_boundary(before.len() - end) || !after.is_char_boundary(after.len() - end)
    {
        end -= 1;
    }
    Some(Step {
        at: start,
        removed: before[start..before.len() - end].to_owned(),
        inserted: after[start..after.len() - end].to_owned(),
        typing: false,
    })
}

/// One letter more, or one letter less, right where the last step ended.
fn joined(last: &mut Step, next: &Step) -> bool {
    let one = |s: &str| s.chars().count() == 1;
    let word = |s: &str| !s.contains(char::is_whitespace);
    if !last.typing || !next.typing {
        return false;
    }
    if next.removed.is_empty()
        && last.removed.is_empty()
        && next.at == last.at + last.inserted.len()
        && one(&next.inserted)
        && word(&next.inserted)
    {
        last.inserted.push_str(&next.inserted);
        return true;
    }
    if next.inserted.is_empty()
        && last.inserted.is_empty()
        && one(&next.removed)
        && next.at + next.removed.len() == last.at
    {
        last.removed.insert_str(0, &next.removed);
        last.at = next.at;
        return true;
    }
    false
}

impl History {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            done: Vec::new(),
            undone: Vec::new(),
        }
    }

    /// The text is now `text`. `typing`: the field itself did it, key by key.
    pub(crate) fn note(&mut self, text: &str, typing: bool) {
        let Some(mut step) = difference(&self.text, text) else {
            return;
        };
        step.typing = typing;
        text.clone_into(&mut self.text);
        self.undone.clear();
        if self.done.last_mut().is_some_and(|last| joined(last, &step)) {
            return;
        }
        self.done.push(step);
        let size = |s: &Step| s.removed.len() + s.inserted.len();
        let mut held: usize = self.done.iter().map(size).sum();
        while self.done.len() > MAX_STEPS || held > MAX_BYTES {
            held -= size(&self.done.remove(0));
        }
    }

    /// The text before the last step, and the caret in it.
    pub(crate) fn undo(&mut self) -> Option<(String, usize)> {
        let mut step = self.done.pop()?;
        step.typing = false;
        let end = step.at + step.inserted.len();
        self.text.replace_range(step.at..end, &step.removed);
        let caret = step.at + step.removed.len();
        self.undone.push(step);
        Some((self.text.clone(), caret))
    }

    pub(crate) fn redo(&mut self) -> Option<(String, usize)> {
        let step = self.undone.pop()?;
        let end = step.at + step.removed.len();
        self.text.replace_range(step.at..end, &step.inserted);
        let caret = step.at + step.inserted.len();
        self.done.push(step);
        Some((self.text.clone(), caret))
    }
}
