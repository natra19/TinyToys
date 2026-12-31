//! The History list: its rows, the item that is expanded in place and the selection across both.

use tt_core::convert::Format;
use tt_core::fold::fold;

use super::{State, View};
use crate::popup::{HistoryRow, HistoryState, PopupEvent, PreviewTarget, RowKind};

pub(in crate::popup) struct Row {
    pub(in crate::popup) id: String,
    pub(in crate::popup) kind: RowKind,
    /// One line.
    pub(in crate::popup) preview: String,
    folded: String,
    pub(in crate::popup) time: String,
    pub(in crate::popup) thumbnail: Option<slint::Image>,
}

impl Row {
    fn new(row: HistoryRow) -> Self {
        let preview = one_line(&row.preview);
        Self {
            // the filter looks through all the history gives (`tt-win` caps it at 512
            // characters), not only what a row can show
            folded: fold(&row.preview.split_whitespace().collect::<Vec<_>>().join(" ")),
            preview,
            id: row.id,
            kind: row.kind,
            time: row.time,
            thumbnail: row.thumbnail.map(slint::Image::from_rgba8),
        }
    }
}

/// Longer text cannot be seen on one row and is slow to lay out.
const ROW_CHARS: usize = 200;

fn one_line(text: &str) -> String {
    text.split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .flat_map(|line| line.chars().chain([' ']))
        .take(ROW_CHARS)
        .collect::<String>()
        .trim_end()
        .replace('\t', " ")
}

pub(in crate::popup) enum History {
    Loading,
    Ready(Vec<Row>),
    Off,
    Unreadable,
}

/// The one item whose formats are listed below it.
pub(super) struct Expanded {
    id: String,
    /// `None` until the engine has said which there are.
    formats: Option<Vec<Format>>,
}

/// One row of the History list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::popup) enum Entry {
    /// Index into [`State::matches`].
    Item(usize),
    /// A format of the expanded item.
    Format(Format),
    /// Says that the expanded item has no formats; it cannot be selected.
    NoFormats,
}

impl State {
    /// The items the filter lets through, in order. Images have no text to find.
    pub(in crate::popup) fn matches(&self) -> Vec<&Row> {
        let History::Ready(rows) = &self.history else {
            return Vec::new();
        };
        let wanted = fold(&self.filter);
        rows.iter()
            .filter(|row| {
                wanted.is_empty() || (row.kind != RowKind::Image && row.folded.contains(&wanted))
            })
            .collect()
    }

    /// Where the expanded item is among [`State::matches`].
    pub(in crate::popup) fn expanded_at(&self) -> Option<usize> {
        let id = &self.expanded.as_ref()?.id;
        self.matches().iter().position(|row| &row.id == id)
    }

    /// The items, with the formats of the expanded one below it.
    pub(in crate::popup) fn entries(&self) -> Vec<Entry> {
        let mut entries: Vec<Entry> = (0..self.matches().len()).map(Entry::Item).collect();
        let formats = self.expanded.as_ref().and_then(|e| e.formats.as_ref());
        if let (Some(at), Some(formats)) = (self.expanded_at(), formats) {
            let children: Vec<Entry> = if formats.is_empty() {
                vec![Entry::NoFormats]
            } else {
                formats.iter().copied().map(Entry::Format).collect()
            };
            entries.splice(at + 1..at + 1, children);
        }
        entries
    }

    /// What Enter would paste from this row.
    pub(super) fn history_choice(&self, index: usize) -> Option<PreviewTarget> {
        let (id, format) = match *self.entries().get(index)? {
            Entry::Item(at) => (self.matches().get(at)?.id.clone(), None),
            Entry::Format(format) => (self.expanded.as_ref()?.id.clone(), Some(format)),
            Entry::NoFormats => return None,
        };
        Some(PreviewTarget::Item { id, format })
    }

    pub(in crate::popup) fn set_history(&mut self, history: HistoryState) {
        // a new reading is under way: the list on screen stays until it is there, with what the
        // user has selected and expanded in it
        if matches!(history, HistoryState::Loading) && matches!(self.history, History::Ready(_)) {
            return;
        }
        let history = match history {
            HistoryState::Loading => {
                self.slow = false;
                History::Loading
            }
            HistoryState::Items(rows) => History::Ready(rows.into_iter().map(Row::new).collect()),
            HistoryState::Off => History::Off,
            HistoryState::Unreadable => History::Unreadable,
        };
        let first = self.first_read && !matches!(history, History::Loading);
        self.first_read &= !first;
        let nothing = match &history {
            History::Off | History::Unreadable => true,
            History::Ready(rows) => rows.is_empty(),
            History::Loading => false,
        };
        self.keeping_selection(|state| state.history = history);
        // once the user has done something, the view never changes by itself
        if first && nothing && !self.touched && self.view == View::History {
            self.view = View::Current;
            self.selected_current = 0;
        }
    }

    pub(in crate::popup) fn set_item_formats(&mut self, id: &str, formats: Vec<Format>) {
        if self.expanded.as_ref().is_some_and(|item| item.id == id) {
            self.keeping_selection(|state| {
                if let Some(item) = &mut state.expanded {
                    item.formats = Some(formats);
                }
            });
        }
    }

    pub(in crate::popup) fn item_removed(&mut self, id: &str) {
        self.keeping_selection(|state| {
            if let History::Ready(rows) = &mut state.history {
                rows.retain(|row| row.id != id);
            }
        });
        self.note = true;
    }

    pub(in crate::popup) fn item_failed(&mut self, id: &str, history: Option<HistoryState>) {
        // a late failure of an item that was collapsed since concerns nothing on screen
        if self.expanded.as_ref().is_none_or(|item| item.id != id) {
            return;
        }
        match history {
            Some(history) => self.set_history(history),
            None => self.item_removed(id),
        }
    }

    pub(in crate::popup) fn filter_changed(&mut self, text: &str) {
        if self.filter != text {
            text.clone_into(&mut self.filter);
            self.expanded = None;
            self.selected_history = 0;
            self.note = false;
        }
    }

    /// Runs a change of the list and finds the selected row again. When it is gone, the item
    /// that took its place is selected.
    fn keeping_selection(&mut self, change: impl FnOnce(&mut Self)) {
        let entry = self.entries().get(self.selected_history).copied();
        let place = match entry {
            Some(Entry::Item(at)) => at,
            _ => self.expanded_at().unwrap_or(0),
        };
        let held = self.history_choice(self.selected_history);
        change(self);
        let count = self.matches().len();
        if self.expanded_at().is_none() {
            self.expanded = None;
        }
        let found = match held {
            Some(PreviewTarget::Item { id, format }) => {
                (self.position(&id, format)).or_else(|| self.position(&id, None))
            }
            _ => None,
        };
        self.selected_history = found.unwrap_or_else(|| {
            let at = place.min(count.saturating_sub(1));
            let entries = self.entries();
            entries
                .iter()
                .position(|entry| *entry == Entry::Item(at))
                .unwrap_or(0)
        });
    }

    fn position(&self, id: &str, format: Option<Format>) -> Option<usize> {
        let wanted = PreviewTarget::Item {
            id: id.to_owned(),
            format,
        };
        (0..self.entries().len()).find(|&at| self.history_choice(at).as_ref() == Some(&wanted))
    }

    /// Right: expands the selected item, or goes into its formats.
    pub(super) fn right(&mut self) -> Vec<PopupEvent> {
        let entries = self.entries();
        let Some(&Entry::Item(at)) = entries.get(self.selected_history) else {
            return Vec::new();
        };
        if self.expanded_at() != Some(at) {
            return self.expand(at);
        }
        if let Some(Entry::Format(_)) = entries.get(self.selected_history + 1) {
            self.selected_history += 1;
            self.note = false;
        }
        Vec::new()
    }

    /// Left: collapses; `None` when nothing is expanded, so the filter gets the key.
    pub(super) fn left(&mut self) -> Option<Vec<PopupEvent>> {
        self.expanded.as_ref()?;
        self.collapse();
        Some(Vec::new())
    }

    /// Closes the expanded item and selects it.
    pub(super) fn collapse(&mut self) {
        if let Some(at) = self.expanded_at() {
            self.selected_history = at;
            self.note = false;
        }
        self.expanded = None;
    }

    /// The chevron of the item in row `index`.
    pub(in crate::popup) fn toggle(&mut self, index: usize) -> Vec<PopupEvent> {
        let Some(&Entry::Item(at)) = self.entries().get(index) else {
            return Vec::new();
        };
        if self.view != View::History {
            Vec::new()
        } else if self.expanded_at() == Some(at) {
            self.collapse();
            Vec::new()
        } else {
            self.expand(at)
        }
    }

    fn expand(&mut self, at: usize) -> Vec<PopupEvent> {
        let Some(id) = self.matches().get(at).map(|row| row.id.clone()) else {
            return Vec::new();
        };
        self.expanded = Some(Expanded {
            id: id.clone(),
            formats: None,
        });
        // nothing else is expanded now, so the item's row is its place in the list
        self.selected_history = at;
        self.note = false;
        vec![PopupEvent::ItemOpened(id)]
    }

    /// The selected row is the expanded item or one of its formats.
    pub(in crate::popup) fn on_expanded(&self) -> bool {
        match self.entries().get(self.selected_history) {
            Some(&Entry::Item(at)) => self.expanded_at() == Some(at),
            Some(Entry::Format(_) | Entry::NoFormats) => true,
            None => false,
        }
    }

    /// A digit on the expanded item or its formats pastes a format; otherwise it is typed.
    pub(super) fn history_digit(&mut self, digit: usize) -> Option<Vec<PopupEvent>> {
        if !self.on_expanded() {
            return None;
        }
        let item = self.expanded.as_ref()?;
        let format = digit
            .checked_sub(1)
            .and_then(|at| item.formats.as_ref()?.get(at));
        let paste = format.map(|&format| {
            PopupEvent::Paste(PreviewTarget::Item {
                id: item.id.clone(),
                format: Some(format),
            })
        });
        Some(paste.into_iter().collect())
    }
}
