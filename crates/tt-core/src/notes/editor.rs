//! The text of one note while its window exists: selection, edits and their undo history.

use std::fmt;

use unicode_segmentation::GraphemeCursor;

use super::block::{Block, parse_line, raw_lines};
use super::{Format, MAX_NOTE_BYTES, TooLarge, format};
use history::{Edit, History};

mod history;
#[cfg(test)]
mod tests;

/// Text, selection and undo history of one note. Offsets are UTF-8 bytes.
///
/// Every action that changes the text is one undo step. Typing reported by
/// [`changed_by_ui`](Editor::changed_by_ui) is grouped by word; call
/// [`break_undo`](Editor::break_undo) after a pause to start a new step.
pub struct Editor {
    text: String,
    anchor: usize,
    cursor: usize,
    history: History,
}

impl fmt::Debug for Editor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editor")
            .field("bytes", &self.text.len())
            .field("selection", &self.selection())
            .finish_non_exhaustive()
    }
}

fn floor(text: &str, at: usize) -> usize {
    text.floor_char_boundary(at.min(text.len()))
}

/// The nearest grapheme boundary at or before `at`, or at or after it.
fn grapheme(text: &str, at: usize, forward: bool) -> usize {
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    if cursor.is_boundary(text, 0).unwrap_or(true) {
        return at;
    }
    let found = if forward {
        cursor.next_boundary(text, 0)
    } else {
        cursor.prev_boundary(text, 0)
    };
    found.ok().flatten().unwrap_or(at)
}

impl Editor {
    /// The caret starts at the end.
    pub fn new(text: impl Into<String>) -> Editor {
        let text = text.into();
        let end = text.len();
        Editor {
            text,
            anchor: end,
            cursor: end,
            history: History::default(),
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// (anchor, cursor).
    pub fn selection(&self) -> (usize, usize) {
        (self.anchor, self.cursor)
    }

    /// Moves the selection without changing text.
    pub fn select(&mut self, anchor: usize, cursor: usize) {
        let anchor = floor(&self.text, anchor);
        let cursor = floor(&self.text, cursor);
        if (anchor, cursor) != self.selection() {
            self.history.seal();
        }
        (self.anchor, self.cursor) = (anchor, cursor);
    }

    /// Records what the text field now holds. On [`TooLarge`] nothing is recorded: show
    /// [`text`](Editor::text) again.
    pub fn changed_by_ui(
        &mut self,
        text: &str,
        anchor: usize,
        cursor: usize,
    ) -> Result<(), TooLarge> {
        if text == self.text {
            self.select(anchor, cursor);
            return Ok(());
        }
        self.check_size(text.len())?;
        let after = (floor(text, anchor), floor(text, cursor));
        let edit = Edit::between(&self.text, text, self.selection(), after);
        edit.redo(&mut self.text);
        (self.anchor, self.cursor) = after;
        self.history.typed(edit);
        Ok(())
    }

    /// Ends the current typing step, for example after a pause.
    pub fn break_undo(&mut self) {
        self.history.seal();
    }

    /// Replaces the selection, as a paste does. Line endings become those of the note.
    pub fn insert(&mut self, text: &str) -> Result<(), TooLarge> {
        self.check_size(text.len())?;
        let newline = self.newline();
        let unified = text.replace("\r\n", "\n").replace('\r', "\n");
        let text = unified.replace('\n', newline);
        let (start, end) = self.ordered();
        let mut out = String::with_capacity(self.text.len() - (end - start) + text.len());
        out.push_str(&self.text[..start]);
        out.push_str(&text);
        out.push_str(&self.text[end..]);
        let caret = start + text.len();
        self.commit(out, (caret, caret))
    }

    /// Wraps the selection or toggles the selected lines; a second time removes the marks.
    pub fn apply(&mut self, format: Format) -> Result<(), TooLarge> {
        let (start, end) = self.ordered();
        let caret = start == end;
        let start = grapheme(&self.text, start, false);
        let end = if caret {
            start
        } else {
            grapheme(&self.text, end, true)
        };
        let selection = if self.anchor <= self.cursor {
            (start, end)
        } else {
            (end, start)
        };
        let outcome = format::apply(&self.text, selection, format);
        self.commit(outcome.text, outcome.selection)
    }

    /// Enter: a new line. In a list it starts the next item, on an empty item it ends the list.
    pub fn enter(&mut self) -> Result<(), TooLarge> {
        let newline = self.newline();
        let (start, end) = self.ordered();
        let mut text = self.text.clone();
        text.replace_range(start..end, "");
        // Not between the CR and the LF of a line ending.
        let at = match text[..start].ends_with('\r') && text[start..].starts_with('\n') {
            true => start - 1,
            false => start,
        };
        let line = raw_lines(&text)
            .find(|r| r.end >= at)
            .map(|r| parse_line(&text, r));
        let marker = line
            .as_ref()
            .filter(|l| at >= l.content.start)
            .and_then(|l| {
                let whole = &text[l.range.clone()];
                let indent = &whole[..whole.len() - whole.trim_start_matches([' ', '\t']).len()];
                let bullet = whole[indent.len()..].chars().next()?;
                let next = match &l.block {
                    Block::Bullet { .. } => format!("{indent}{bullet} "),
                    Block::Check { .. } => format!("{indent}{bullet} [ ] "),
                    Block::Numbered { label, .. } => {
                        let number: u64 = label.trim_end_matches('.').parse().ok()?;
                        format!("{indent}{}. ", number + 1)
                    }
                    _ => return None,
                };
                Some((
                    next,
                    l.range.clone(),
                    text[l.content.clone()].trim().is_empty(),
                ))
            });
        let caret = match marker {
            Some((_, range, true)) => {
                text.replace_range(range.clone(), "");
                range.start
            }
            Some((next, _, false)) => {
                let spaces = text[at..].len() - text[at..].trim_start_matches([' ', '\t']).len();
                let inserted = format!("{newline}{next}");
                text.replace_range(at..at + spaces, &inserted);
                at + inserted.len()
            }
            None => {
                text.insert_str(at, newline);
                at + newline.len()
            }
        };
        self.commit(text, (caret, caret))
    }

    /// Ticks or unticks the checklist item on a line of [`lines`](super::lines). Only the mark
    /// changes. `false` if that line is not a checklist item.
    pub fn toggle_check(&mut self, line_index: usize) -> bool {
        let Some(range) = raw_lines(&self.text).nth(line_index) else {
            return false;
        };
        let line = parse_line(&self.text, range.clone());
        let Block::Check { done, .. } = line.block else {
            return false;
        };
        let Some(bracket) = self.text[range.clone()].find('[') else {
            return false;
        };
        let at = range.start + bracket + 1;
        let edit = Edit {
            at,
            removed: self.text[at..at + 1].to_owned(),
            inserted: if done { " " } else { "x" }.to_owned(),
            before: self.selection(),
            after: self.selection(),
        };
        edit.redo(&mut self.text);
        self.history.single(edit);
        true
    }

    pub fn undo(&mut self) -> bool {
        match self.history.undo(&mut self.text) {
            Some(selection) => {
                (self.anchor, self.cursor) = selection;
                true
            }
            None => false,
        }
    }

    pub fn redo(&mut self) -> bool {
        match self.history.redo(&mut self.text) {
            Some(selection) => {
                (self.anchor, self.cursor) = selection;
                true
            }
            None => false,
        }
    }

    /// Takes new text, for example after the file changed, and forgets the history.
    pub fn reset(&mut self, text: impl Into<String>) {
        *self = Editor::new(text);
    }

    fn ordered(&self) -> (usize, usize) {
        (self.anchor.min(self.cursor), self.anchor.max(self.cursor))
    }

    /// The note's line ending; CRLF for a note without any.
    fn newline(&self) -> &'static str {
        if self.text.contains('\n') && !self.text.contains("\r\n") {
            "\n"
        } else {
            "\r\n"
        }
    }

    /// A text over the limit is refused unless it does not grow.
    fn check_size(&self, length: usize) -> Result<(), TooLarge> {
        if length > MAX_NOTE_BYTES && length > self.text.len() {
            Err(TooLarge)
        } else {
            Ok(())
        }
    }

    /// Makes `text` the content as one undo step.
    fn commit(&mut self, text: String, selection: (usize, usize)) -> Result<(), TooLarge> {
        self.check_size(text.len())?;
        if text != self.text {
            let edit = Edit::between(&self.text, &text, self.selection(), selection);
            self.history.single(edit);
            self.text = text;
        }
        (self.anchor, self.cursor) = selection;
        Ok(())
    }
}
