//! The text each response view shows. Runs on the worker: bodies can be large.

use std::sync::atomic::AtomicBool;

use tt_format::{Format, Indent, Request, Style};
use tt_http::decode::{self, Text};

use super::{Outcome, size_text};
use crate::viewer::Language;

/// Pretty is off above this.
pub(crate) const PRETTY_LIMIT: u64 = tt_format::MAX_INPUT as u64;
/// What is shown of a larger body.
pub(crate) const PREFIX: usize = 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewKind {
    Pretty,
    Raw,
    Headers,
    Sent,
}

pub(crate) struct Shown {
    pub(crate) text: String,
    pub(crate) language: Language,
    /// The line above the text; empty for none.
    pub(crate) note: String,
}

fn shown(text: String, note: impl Into<String>) -> Shown {
    Shown {
        text,
        language: Language::Plain,
        note: note.into(),
    }
}

/// The media type decides; without a helpful one, how the text starts.
fn format_of(content_type: Option<&str>, text: &str) -> Option<(Format, Language)> {
    let media = content_type
        .and_then(|t| t.split(';').next())
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let json = (Format::Json, Language::Json);
    let xml = (Format::Xml, Language::Xml);
    if media.ends_with("/json") || media.ends_with("+json") {
        Some(json)
    } else if media.ends_with("/xml") || media.ends_with("+xml") && media != "image/svg+xml" {
        Some(xml)
    } else if media.is_empty() || media == "text/plain" {
        matches!(text.trim_start().chars().next(), Some('{' | '[')).then_some(json)
    } else {
        None
    }
}

fn body_text(outcome: &Outcome, most: usize) -> Result<Shown, Shown> {
    let bytes = outcome.body.read(most).map_err(|_| {
        shown(
            String::new(),
            "Couldn't read the stored response. Send again.",
        )
    })?;
    match decode::text(&bytes, outcome.header("Content-Type")) {
        Text::Binary => Err(shown(String::new(), "Binary data. Save it to look at it.")),
        Text::Text { text, unreadable } => {
            // a cut in the middle of a character is no fault of the server
            let note = if unreadable && (bytes.len() as u64) == outcome.body.len() {
                "Shown as UTF-8; some characters could not be read."
            } else {
                ""
            };
            Ok(shown(text, note))
        }
    }
}

fn body(outcome: &Outcome, pretty: bool, cancel: &AtomicBool) -> Shown {
    let len = outcome.body.len();
    if len > PRETTY_LIMIT {
        return match body_text(outcome, PREFIX) {
            Ok(mut out) => {
                out.note = format!(
                    "Showing the first 1 MB of {}. Pretty is off above 16 MB. Save the file to \
                     see the rest.",
                    size_text(len)
                );
                out
            }
            Err(out) => out,
        };
    }
    let mut out = match body_text(outcome, len as usize) {
        Ok(out) => out,
        Err(out) => return out,
    };
    if pretty && let Some((format, language)) = format_of(outcome.header("Content-Type"), &out.text)
    {
        let request = Request {
            format,
            text: &out.text,
            style: Style::Beautify,
            indent: Indent::Two,
        };
        // a body that does not parse is shown as received
        if let Ok(formatted) = tt_format::run(&request, cancel) {
            out.text = formatted.text;
            out.language = language;
        }
    }
    out
}

pub(crate) fn headers_text(outcome: &Outcome) -> String {
    outcome
        .headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\n"))
        .collect()
}

fn sent(outcome: &Outcome) -> Shown {
    let sent = &outcome.sent;
    let mut text = format!("{}\n", sent.request_line);
    for (name, value) in &sent.headers {
        text.push_str(&format!("{name}: {value}\n"));
    }
    if !sent.body.is_empty() {
        text.push('\n');
        text.push_str(&sent.body);
    }
    let cut = if sent.body_truncated {
        " The body is cut at 1 MB."
    } else {
        ""
    };
    shown(
        text,
        format!("Request passed to Windows. Secrets are hidden. Windows may reorder headers.{cut}"),
    )
}

pub(crate) fn view(outcome: &Outcome, kind: ViewKind, cancel: &AtomicBool) -> Shown {
    match kind {
        ViewKind::Pretty => body(outcome, true, cancel),
        ViewKind::Raw => body(outcome, false, cancel),
        ViewKind::Headers => shown(headers_text(outcome), ""),
        ViewKind::Sent => sent(outcome),
    }
}

/// The kind of picture Windows' codecs can show, by how the body starts. SVG is text.
pub(crate) fn picture_kind(outcome: &Outcome) -> Option<&'static str> {
    let start = outcome.body.read(12).ok()?;
    let webp = start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP");
    [
        (start.starts_with(b"\x89PNG\r\n\x1a\n"), "PNG"),
        (start.starts_with(b"\xff\xd8\xff"), "JPEG"),
        (
            start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a"),
            "GIF",
        ),
        (
            start.starts_with(b"BM") && is_media(outcome, "image/"),
            "BMP",
        ),
        (webp, "WebP"),
    ]
    .into_iter()
    .find_map(|(found, kind)| found.then_some(kind))
}

fn is_media(outcome: &Outcome, kind: &str) -> bool {
    outcome
        .header("Content-Type")
        .is_some_and(|t| t.trim().to_ascii_lowercase().starts_with(kind))
}
