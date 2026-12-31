//! Data for an open popup: the current clipboard, previews and the history.

use tt_core::convert::{Format, available_formats, preview};
use tt_win::clipboard::{Content, Snapshot};
use tt_win::clipboard_history::{HistoryEntry, HistoryError, ItemKind};

use super::convert::{Converted, Source};
use super::desktop::Desktop;
use super::{Engine, Event, Options, messages};
use crate::popup::{Current, HistoryRow, HistoryState, PreviewTarget, RowKind};
use crate::popup_events::PopupUpdate;

/// Longest side of a history thumbnail, in pixels.
const THUMBNAIL: u32 = 64;

/// What the popup was opened with.
pub(crate) struct Session<T> {
    pub(super) target: Option<T>,
    pub(super) snapshot: Snapshot,
    pub(super) content: Content,
    /// The history item read last, so that moving in its format list reads it once.
    item: Option<(String, Source)>,
}

impl<D: Desktop> Engine<D> {
    /// Reads the clipboard and asks for the popup. An empty clipboard still opens it: the
    /// history is there.
    pub(crate) fn open_popup(&mut self, target: Option<D::Target>, options: &Options) {
        self.begin_run();
        let (snapshot, content) = match self.hold_clipboard() {
            Ok(held) => held,
            Err(message) => return self.notice(message),
        };
        let source = Source::of_clipboard(&content);
        let formats = available_formats(&source.input());
        let message = if content.is_empty() {
            Some(messages::EMPTY)
        } else if formats.is_empty() {
            Some(if source.input().is_too_large() {
                messages::TOO_LARGE
            } else {
                messages::NOTHING_TO_PASTE
            })
        } else {
            None
        };
        let current = Current {
            source: describe(&content),
            formats,
            private: content.privacy.is_private(),
            cannot_restore: options.restore && !snapshot.is_faithful(),
            message: message.map(str::to_owned),
            collected: self.collection.count(snapshot.sequence),
        };
        self.session = Some(Session {
            target,
            snapshot,
            content,
            item: None,
        });
        self.update(PopupUpdate::Open(Box::new(current)));
    }

    /// The popup closed: the snapshot is dropped.
    pub(crate) fn close_popup(&mut self) {
        self.session = None;
    }

    pub(crate) fn preview(&mut self, wanted: PreviewTarget) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let (source, format) = match &wanted {
            PreviewTarget::Current(format) => {
                (Source::of_clipboard(&session.content), Some(*format))
            }
            PreviewTarget::Item { id, format } => {
                let id = id.clone();
                let format = *format;
                match self.item_source(&id) {
                    Ok(source) => (source, format),
                    Err(error) => return self.history_failed(&id, error),
                }
            }
        };
        // private content is never previewed
        if source.private {
            return;
        }
        let text = self.preview_text(source, format);
        self.update(PopupUpdate::Preview(wanted, text));
    }

    fn preview_text(&mut self, source: Source, format: Option<Format>) -> Result<String, String> {
        let format = match format {
            Some(Format::PngFile) => return Ok("PNG image".to_owned()),
            Some(format) => format,
            None => match source.text.as_deref() {
                Some(text) => return Ok(preview(text)),
                None => match available_formats(&source.input()).first() {
                    Some(&Format::PngFile) | None => return Ok("Image".to_owned()),
                    Some(&format) => format,
                },
            },
        };
        match self.converter.convert(format, source) {
            Ok(Converted::Text(text)) => Ok(preview(&text)),
            Ok(Converted::File(_, contents)) => Ok(preview(
                String::from_utf8_lossy(&contents).trim_start_matches('\u{FEFF}'),
            )),
            Err(_) => Err(messages::CONVERT_FAILED.to_owned()),
        }
    }

    /// A copy of the item's content, from the cache or the history.
    fn item_source(&mut self, id: &str) -> Result<Source, HistoryError> {
        let cached = self
            .session
            .as_ref()
            .and_then(|session| session.item.as_ref())
            .filter(|(cached, _)| cached == id);
        if let Some((_, source)) = cached {
            return Ok(copy_of(source));
        }
        let source = Source::of_history(&self.desktop.history_item(id)?);
        let copy = copy_of(&source);
        if let Some(session) = self.session.as_mut() {
            session.item = Some((id.to_owned(), source));
        }
        Ok(copy)
    }

    pub(crate) fn item_formats(&mut self, id: &str) {
        match self.item_source(id) {
            Ok(source) => {
                let formats = available_formats(&source.input());
                self.update(PopupUpdate::ItemFormats(id.to_owned(), formats));
            }
            Err(error) => self.history_failed(id, error),
        }
    }

    pub(crate) fn history(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.update(PopupUpdate::History(HistoryState::Loading));
        let state = match self.desktop.history() {
            Ok(entries) => {
                let now = tt_win::clock::local_time(self.desktop.now());
                HistoryState::Items(entries.into_iter().map(|e| row(e, now)).collect())
            }
            Err(HistoryError::Disabled) => HistoryState::Off,
            Err(error) => {
                tracing::warn!(%error, "history not read");
                HistoryState::Unreadable
            }
        };
        self.update(PopupUpdate::History(state));
    }

    /// The popup decides whether the item still matters.
    fn history_failed(&mut self, id: &str, error: HistoryError) {
        let history = match error {
            HistoryError::Removed => None,
            HistoryError::Disabled => Some(HistoryState::Off),
            error => {
                tracing::warn!(%error, "history item not read");
                Some(HistoryState::Unreadable)
            }
        };
        self.update(PopupUpdate::ItemFailed(id.to_owned(), history));
    }

    fn update(&mut self, update: PopupUpdate) {
        (self.emit)(Event::Popup(update));
    }
}

fn copy_of(source: &Source) -> Source {
    Source {
        text: source.text.clone(),
        html: source.html.clone(),
        png: source.png.clone(),
        dib: source.dib.clone(),
        private: source.private,
    }
}

/// "HTML text, 412 characters"
fn describe(content: &Content) -> String {
    let characters = content.text.as_ref().map(|text| text.chars().count());
    // the length of a password is itself worth hiding
    if content.privacy.is_private() && characters.is_some() {
        return "Private text".to_owned();
    }
    match characters {
        Some(count) if count > 0 => {
            let kind = if content.html.is_some() {
                "HTML text"
            } else {
                "Text"
            };
            let unit = if count == 1 {
                "character"
            } else {
                "characters"
            };
            format!("{kind}, {count} {unit}")
        }
        _ if content.html.is_some() => "HTML".to_owned(),
        _ if content.image.is_some() => "Image".to_owned(),
        _ if !content.files.is_empty() => "Files".to_owned(),
        _ => "Clipboard".to_owned(),
    }
}

fn row(entry: HistoryEntry, now: Option<tt_core::convert::LocalTime>) -> HistoryRow {
    let time = tt_win::clock::local_time(entry.copied).map_or_else(String::new, |time| {
        let clock = format!("{:02}:{:02}", time.hour, time.minute);
        let today = now
            .is_some_and(|now| (now.year, now.month, now.day) == (time.year, time.month, time.day));
        if today {
            clock
        } else {
            format!("{:04}-{:02}-{:02} {clock}", time.year, time.month, time.day)
        }
    });
    let image = entry
        .bitmap
        .and_then(|png| tt_win::imaging::thumbnail(&png, THUMBNAIL).ok());
    let text = entry
        .preview
        .map(|text| text.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_else(|| match &image {
            Some(image) => format!("Image, {} x {}", image.source.0, image.source.1),
            None => String::new(),
        });
    let thumbnail = image.map(|image| {
        slint::SharedPixelBuffer::clone_from_slice(&image.rgba, image.width, image.height)
    });
    HistoryRow {
        id: entry.id,
        kind: match entry.kind {
            // an item without text, HTML or picture has nothing of its own to show
            ItemKind::Text | ItemKind::Other => RowKind::Text,
            ItemKind::Html => RowKind::Html,
            ItemKind::Image => RowKind::Image,
        },
        preview: text,
        time,
        thumbnail,
    }
}
