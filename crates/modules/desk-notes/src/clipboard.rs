//! What the worker asks of Windows besides files: the clipboard and opening links.

use tt_core::convert::{CfHtml, html_to_markdown};
use tt_core::notes::MAX_NOTE_BYTES;
use tt_win::clipboard::{self, ClipboardError, Content, Item, Privacy, READ_TIMEOUT, Retention};

/// Windows, or a stand-in for tests.
pub(crate) trait System: Send {
    fn read(&mut self) -> Result<Content, ClipboardError>;
    fn write_text(&mut self, text: String) -> Result<(), ClipboardError>;
    /// Opens an address already checked by `links`. False if nothing could.
    fn open_link(&mut self, url: &str) -> bool;
}

pub(crate) struct Windows;

impl System for Windows {
    fn read(&mut self) -> Result<Content, ClipboardError> {
        clipboard::read(READ_TIMEOUT)
    }

    fn write_text(&mut self, text: String) -> Result<(), ClipboardError> {
        clipboard::write(
            vec![Item::Text(text)],
            Retention::Normal,
            &Privacy::default(),
            None,
            READ_TIMEOUT,
        )
        .map(drop)
    }

    fn open_link(&mut self, url: &str) -> bool {
        tt_win::shell::open_url(url)
            .inspect_err(|error| tracing::warn!(%error, "link not opened"))
            .is_ok()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    Empty,
    NoText,
    Busy,
    Private,
    TooLarge,
}

impl Refusal {
    pub(crate) fn message(self) -> &'static str {
        match self {
            Refusal::Empty => "Clipboard is empty.",
            Refusal::NoText => "Clipboard has no text.",
            Refusal::Busy => "Clipboard is busy. Try again.",
            Refusal::Private => "Private content isn't saved to notes.",
            Refusal::TooLarge => "Text is too large for a note.",
        }
    }
}

/// How the text is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    /// A new note: HTML becomes Markdown.
    Markdown,
    /// A paste into a note.
    Plain,
}

fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

fn markdown(html: &[u8]) -> Option<String> {
    let markdown = html_to_markdown(&CfHtml::parse(html).fragment).ok()?;
    (!markdown.trim().is_empty()).then(|| crlf(&markdown))
}

/// The text a note may take from this clipboard.
pub(crate) fn text_from(
    content: Result<Content, ClipboardError>,
    flavor: Flavor,
) -> Result<String, Refusal> {
    let content = match content {
        Ok(content) => content,
        Err(ClipboardError::TooLarge) => return Err(Refusal::TooLarge),
        Err(error) => {
            tracing::warn!(%error, "clipboard not read");
            return Err(Refusal::Busy);
        }
    };
    if content.privacy.is_private() {
        return Err(Refusal::Private);
    }
    if content.is_empty() {
        return Err(Refusal::Empty);
    }
    let converted = match flavor {
        Flavor::Markdown => content.html.as_deref().and_then(markdown),
        Flavor::Plain => None,
    };
    let text = converted.or(content.text).filter(|text| !text.is_empty());
    match text {
        None => Err(Refusal::NoText),
        Some(text) if text.len() > MAX_NOTE_BYTES => Err(Refusal::TooLarge),
        Some(text) => Ok(text),
    }
}
