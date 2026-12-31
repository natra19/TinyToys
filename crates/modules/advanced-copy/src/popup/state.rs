//! What the popup shows and what each key does. No window here.

use super::{Current, PopupEvent, PreviewTarget};

#[path = "state/history.rs"]
mod history;
use history::Expanded;
pub(super) use history::{Entry, History};

#[cfg(test)]
#[path = "state/tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    Current,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Key {
    Tab,
    Up,
    Down,
    Left,
    /// `caret_at_end` is about the filter field.
    Right {
        caret_at_end: bool,
    },
    Enter,
    Escape,
    Digit(usize),
    /// Ctrl+Backspace.
    ClearShortcut,
}

pub(super) struct State {
    pub(super) current: Current,
    pub(super) view: View,
    pub(super) selected_current: usize,
    pub(super) history: History,
    pub(super) filter: String,
    /// A row of [`State::entries`].
    selected_history: usize,
    expanded: Option<Expanded>,
    /// The user has pressed a key or clicked.
    touched: bool,
    /// The history has not been read yet.
    first_read: bool,
    /// An item was removed while the popup was open.
    pub(super) note: bool,
    /// Loading has taken long enough to say so.
    pub(super) slow: bool,
    target: Option<PreviewTarget>,
    pub(super) preview: Option<Result<String, String>>,
}

impl State {
    /// History is what it opens on, unless the clipboard is private: that content is never
    /// in the history, and Enter would paste something older.
    pub(super) fn new(current: Current) -> Self {
        let view = if current.private {
            View::Current
        } else {
            View::History
        };
        Self {
            current,
            view,
            selected_current: 0,
            history: History::Loading,
            filter: String::new(),
            selected_history: 0,
            expanded: None,
            touched: false,
            first_read: true,
            note: false,
            slow: false,
            target: None,
            preview: None,
        }
    }

    /// The popup has the keyboard: only now can the history be read.
    pub(super) fn focused(&mut self) -> Vec<PopupEvent> {
        match (self.view, &self.history) {
            (View::History, History::Loading) => vec![PopupEvent::HistoryOpened],
            _ => Vec::new(),
        }
    }

    pub(super) fn touch(&mut self) {
        self.touched = true;
    }

    /// The selected row of the list on screen.
    pub(super) fn selected(&self) -> usize {
        match self.view {
            View::Current => self.selected_current,
            View::History => self.selected_history,
        }
    }

    pub(super) fn row_count(&self) -> usize {
        match self.view {
            View::Current if self.current.message.is_some() => 0,
            View::Current => self.current.formats.len(),
            View::History => self.entries().len(),
        }
    }

    /// What Enter would paste.
    fn choice(&self, index: usize) -> Option<PreviewTarget> {
        match self.view {
            View::Current if index >= self.row_count() => None,
            View::Current => Some(PreviewTarget::Current(self.current.formats[index])),
            View::History => self.history_choice(index),
        }
    }

    /// The preview that is shown now: in History only while an item is expanded, none for
    /// private content.
    fn wanted_preview(&self) -> Option<PreviewTarget> {
        match self.view {
            View::History if self.expanded.is_none() => None,
            View::Current if self.current.private => None,
            _ => self.choice(self.selected()),
        }
    }

    /// Call after every change: asks for the preview when the selection moved.
    pub(super) fn sync_preview(&mut self) -> Option<PopupEvent> {
        let wanted = self.wanted_preview();
        if wanted == self.target {
            return None;
        }
        self.target.clone_from(&wanted);
        self.preview = None;
        wanted.map(PopupEvent::PreviewWanted)
    }

    pub(super) fn set_preview(&mut self, target: &PreviewTarget, text: Result<String, String>) {
        if self.target.as_ref() == Some(target) {
            self.preview = Some(text);
        }
    }

    pub(super) fn set_collected(&mut self, count: usize) {
        self.current.collected = count;
    }

    /// `None`: the key is not the popup's, so the filter field gets it.
    pub(super) fn key(&mut self, key: Key) -> Option<Vec<PopupEvent>> {
        let in_history = self.view == View::History;
        let events = match key {
            Key::Tab => self.switch(),
            Key::Up => self.step(self.row_count().saturating_sub(1)),
            Key::Down => self.step(1),
            Key::Left if in_history => return self.left(),
            Key::Left => Vec::new(),
            Key::Right { caret_at_end } if in_history => {
                if !caret_at_end {
                    return None;
                }
                self.right()
            }
            Key::Right { .. } => Vec::new(),
            Key::Enter => self.enter(),
            Key::Escape => self.escape(),
            Key::Digit(digit) if in_history => return self.history_digit(digit),
            Key::Digit(digit) => self.paste(digit.wrapping_sub(1)),
            Key::ClearShortcut if in_history => return None,
            Key::ClearShortcut => self.clear_collection(),
        };
        Some(events)
    }

    fn step(&mut self, by: usize) -> Vec<PopupEvent> {
        let count = self.row_count();
        if count > 0 {
            let mut next = (self.selected() + by) % count;
            self.note = false;
            match self.view {
                View::Current => self.selected_current = next,
                View::History => {
                    if self.entries()[next] == Entry::NoFormats {
                        next = (next + by) % count;
                    }
                    self.selected_history = next;
                }
            }
        }
        Vec::new()
    }

    /// Tab: between Current and History.
    fn switch(&mut self) -> Vec<PopupEvent> {
        self.note = false;
        match self.view {
            View::Current => {
                self.view = View::History;
                if !matches!(self.history, History::Ready(_)) {
                    self.history = History::Loading;
                    self.slow = false;
                }
                vec![PopupEvent::HistoryOpened]
            }
            View::History => {
                self.collapse();
                self.view = View::Current;
                self.selected_current = 0;
                Vec::new()
            }
        }
    }

    pub(super) fn show_view(&mut self, view: View) -> Vec<PopupEvent> {
        if self.view == view {
            return Vec::new();
        }
        self.switch()
    }

    /// A click on a row, or a digit.
    pub(super) fn paste(&mut self, index: usize) -> Vec<PopupEvent> {
        self.choice(index)
            .map(PopupEvent::Paste)
            .into_iter()
            .collect()
    }

    fn enter(&mut self) -> Vec<PopupEvent> {
        match (self.view, &self.history) {
            (View::History, History::Off) => vec![PopupEvent::OpenClipboardSettings],
            _ => self.paste(self.selected()),
        }
    }

    fn escape(&mut self) -> Vec<PopupEvent> {
        if self.view == View::History && !self.filter.is_empty() && self.has_filter() {
            self.filter_changed("");
            return Vec::new();
        }
        vec![PopupEvent::Closed(super::CloseReason::Escape)]
    }

    /// History has a filter field unless there is nothing it could ever filter.
    pub(super) fn has_filter(&self) -> bool {
        matches!(self.history, History::Loading | History::Ready(_))
    }

    pub(super) fn clear_collection(&mut self) -> Vec<PopupEvent> {
        if self.current.collected > 0 {
            vec![PopupEvent::ClearCollection]
        } else {
            Vec::new()
        }
    }
}
