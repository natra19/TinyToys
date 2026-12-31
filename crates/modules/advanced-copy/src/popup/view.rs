//! Writes the state into the window. Lists change only the rows that differ.

use std::rc::Rc;

use slint::{Image, Model, ModelRc, VecModel};
use tt_core::convert::Format;

use super::RowKind;
use super::state::{Entry, History, State, View};
use super::ui::{KeyHint, PasteWindow, PopupRow, PopupView, RowIcon};

/// More than the preview's six lines can show.
const PREVIEW_CHARS: usize = 2000;

const PRIVATE: &str = "Private content. Preview hidden.";
const CANNOT_RESTORE: &str = "Your current clipboard can't be restored after this paste.";
const REMOVED: &str = "This item is no longer available.";
const NO_FORMATS: &str = "No other formats";

fn format_row(format: Format) -> (&'static str, &'static str, RowIcon) {
    match format {
        Format::PlainText => ("plain-text", "Plain text", RowIcon::Text),
        Format::Markdown => ("markdown", "Markdown", RowIcon::Markdown),
        Format::Json => ("json", "JSON", RowIcon::Json),
        Format::NoLineBreaks => (
            "no-line-breaks",
            "Text without line breaks",
            RowIcon::NoLineBreaks,
        ),
        Format::TextFile => ("txt-file", "File (.txt)", RowIcon::Document),
        Format::HtmlFile => ("html-file", "File (.html)", RowIcon::Html),
        Format::PngFile => ("png-file", "File (.png)", RowIcon::Image),
    }
}

fn row(id: String, icon: RowIcon, label: &str) -> PopupRow {
    PopupRow {
        id: id.into(),
        icon,
        label: label.into(),
        ..Default::default()
    }
}

/// `digit` counts from 1; only the first nine rows have a key.
fn choice_row(format: Format, digit: usize) -> PopupRow {
    let (id, name, icon) = format_row(format);
    PopupRow {
        digit: i32::try_from(digit).ok().filter(|&d| d <= 9).unwrap_or(0),
        ..row(format!("popup-format-{id}"), icon, name)
    }
}

fn history_rows(state: &State) -> Vec<PopupRow> {
    let items = state.matches();
    let expanded = state.expanded_at();
    // the captions show only while the keys work
    let keys = state.on_expanded();
    let mut digit = 0;
    state
        .entries()
        .into_iter()
        .map(|entry| match entry {
            Entry::Item(at) => {
                let item = items[at];
                let icon = match item.kind {
                    RowKind::Text => RowIcon::Text,
                    RowKind::Html => RowIcon::Html,
                    RowKind::Image => RowIcon::Image,
                };
                PopupRow {
                    trailing: item.time.as_str().into(),
                    has_thumbnail: item.thumbnail.is_some(),
                    thumbnail: item.thumbnail.clone().unwrap_or_default(),
                    chevron: true,
                    expanded: expanded == Some(at),
                    ..row(format!("popup-history-{at}"), icon, &item.preview)
                }
            }
            Entry::Format(format) => {
                digit += 1;
                PopupRow {
                    child: true,
                    ..choice_row(format, if keys { digit } else { 0 })
                }
            }
            Entry::NoFormats => PopupRow {
                child: true,
                quiet: true,
                ..row("popup-no-formats".into(), RowIcon::Text, NO_FORMATS)
            },
        })
        .collect()
}

fn rows(state: &State) -> Vec<PopupRow> {
    match state.view {
        View::Current if state.current.message.is_some() => Vec::new(),
        View::Current => (state.current.formats.iter().zip(1..))
            .map(|(&format, digit)| choice_row(format, digit))
            .collect(),
        View::History => history_rows(state),
    }
}

/// Changes the model row by row, so that unchanged rows are not rebuilt.
fn update(model: &VecModel<PopupRow>, rows: Vec<PopupRow>) {
    let length = rows.len();
    for (at, row) in rows.into_iter().enumerate() {
        match model.row_data(at) {
            Some(old) if old == row => {}
            Some(_) => model.set_row_data(at, row),
            None => model.push(row),
        }
    }
    while model.row_count() > length {
        model.remove(model.row_count() - 1);
    }
}

/// The text of a message in place of the list, its second line and whether it has the button.
fn message(state: &State) -> (String, String, bool) {
    let text = |a: &str| (a.to_owned(), String::new(), false);
    match (state.view, &state.history) {
        (View::Current, _) => text(state.current.message.as_deref().unwrap_or_default()),
        (View::History, History::Loading) if state.slow => text("Reading clipboard history..."),
        (View::History, History::Loading) => text(""),
        (View::History, History::Off) => (
            "Clipboard history is off in Windows.".into(),
            String::new(),
            true,
        ),
        (View::History, History::Unreadable) => (
            "Can't read clipboard history.".into(),
            "Current still works. Press Tab.".into(),
            false,
        ),
        (View::History, History::Ready(all)) if all.is_empty() => {
            text("Clipboard history is empty.")
        }
        (View::History, History::Ready(all)) if state.matches().is_empty() => {
            let images = all.iter().any(|row| row.kind == RowKind::Image);
            (
                format!("No items match \u{201c}{}\u{201d}.", state.filter),
                if images {
                    "Images are hidden while filtering.".into()
                } else {
                    String::new()
                },
                false,
            )
        }
        (View::History, History::Ready(_)) => text(""),
    }
}

/// The preview box: whether it is there, its text and, for a copied image, the picture.
fn preview(state: &State) -> (bool, String, Option<Image>) {
    let collapsed = state.view == View::History && state.expanded_at().is_none();
    if collapsed || state.row_count() == 0 {
        return (false, String::new(), None);
    }
    if state.view == View::Current && state.current.private {
        return (true, PRIVATE.into(), None);
    }
    let picture = match state.entries().get(state.selected()) {
        Some(&Entry::Item(at)) if state.view == View::History => state
            .matches()
            .get(at)
            .and_then(|row| row.thumbnail.clone()),
        _ => None,
    };
    let text = match &state.preview {
        Some(Ok(text) | Err(text)) => text.chars().take(PREVIEW_CHARS).collect(),
        None => String::new(),
    };
    (true, text, picture)
}

fn hint(key: &str, label: &str) -> KeyHint {
    KeyHint {
        key: key.into(),
        label: label.into(),
    }
}

/// Which set of hints the footer shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Footer {
    Current {
        can_paste: bool,
    },
    HistoryOff,
    /// Nothing to select in History.
    NoItems,
    Item,
    ExpandedItem,
    Format,
}

fn footer(state: &State) -> Footer {
    if state.view == View::Current {
        return Footer::Current {
            can_paste: state.row_count() > 0,
        };
    }
    if matches!(state.history, History::Off) {
        return Footer::HistoryOff;
    }
    match state.entries().get(state.selected()) {
        None => Footer::NoItems,
        Some(&Entry::Item(at)) if state.expanded_at() == Some(at) => Footer::ExpandedItem,
        Some(Entry::Item(_)) => Footer::Item,
        Some(Entry::Format(_) | Entry::NoFormats) => Footer::Format,
    }
}

fn hints(footer: Footer) -> Vec<KeyHint> {
    let close = || hint("Esc", "close");
    let as_copied = || hint("Enter", "paste as copied");
    let collapse = || hint("\u{2190}", "collapse");
    match footer {
        Footer::Current { can_paste } => can_paste
            .then(|| hint("Enter", "paste"))
            .into_iter()
            .chain([hint("Tab", "history"), close()])
            .collect(),
        Footer::HistoryOff => vec![
            hint("Enter", "open settings"),
            hint("Tab", "current"),
            close(),
        ],
        Footer::NoItems => vec![hint("Tab", "current"), close()],
        // no room for `Tab current`; the tabs say the key in their tooltip
        Footer::Item => vec![as_copied(), hint("\u{2192}", "formats"), close()],
        Footer::ExpandedItem => vec![as_copied(), collapse(), close()],
        Footer::Format => vec![hint("Enter", "paste"), collapse(), close()],
    }
}

/// The models the window shows, kept so that they can be changed in place.
pub(super) struct Models {
    rows: Rc<VecModel<PopupRow>>,
    hints_for: std::cell::Cell<Option<Footer>>,
}

impl Models {
    pub(super) fn new(window: &PasteWindow) -> Self {
        let rows = Rc::new(VecModel::default());
        window.set_rows(ModelRc::from(rows.clone()));
        Self {
            rows,
            hints_for: std::cell::Cell::new(None),
        }
    }

    pub(super) fn render(&self, window: &PasteWindow, state: &State) {
        update(&self.rows, rows(state));
        window.set_view(match state.view {
            View::Current => PopupView::Current,
            View::History => PopupView::History,
        });
        let context = match state.view {
            View::Current => state.current.source.as_str(),
            View::History => "",
        };
        window.set_context(context.into());
        let collected = match state.current.collected {
            0 => String::new(),
            1 => "1 item collected".to_owned(),
            count => format!("{count} items collected"),
        };
        window.set_collected(collected.into());
        window.set_has_filter(state.has_filter());
        // only when it differs: setting it moves nothing the user is typing
        if window.get_filter() != state.filter.as_str() {
            window.set_filter(state.filter.as_str().into());
        }
        let expanded = match state.view {
            View::History => state.expanded_at(),
            View::Current => None,
        };
        let children = self.rows.iter().filter(|row| row.child).count();
        window.set_expanded_row(expanded.and_then(|at| i32::try_from(at).ok()).unwrap_or(-1));
        window.set_child_rows(i32::try_from(children).unwrap_or(0));
        window.set_selected(if state.row_count() == 0 {
            -1
        } else {
            i32::try_from(state.selected()).unwrap_or(0)
        });
        let (text, sub, button) = message(state);
        window.set_message(text.into());
        window.set_message_sub(sub.into());
        window.set_message_button(button);
        let note = state.note && state.view == View::History;
        window.set_note(if note { REMOVED } else { "" }.into());
        let (shown, text, picture) = preview(state);
        window.set_has_preview(shown);
        window.set_preview(text.into());
        window.set_has_preview_image(picture.is_some());
        window.set_preview_image(picture.unwrap_or_default());
        let warns = state.current.cannot_restore;
        window.set_warning(if warns { CANNOT_RESTORE } else { "" }.into());
        let footer = footer(state);
        if self.hints_for.replace(Some(footer)) != Some(footer) {
            window.set_hints(ModelRc::new(VecModel::from(hints(footer))));
        }
    }
}
