//! Paste formats of Advanced Copy: which ones the clipboard allows and what each produces.

use std::fmt;

use thiserror::Error;

pub mod cf_html;
pub mod html;
pub mod json;
pub mod lines;
pub mod preview;
pub mod temp_file;

#[cfg(test)]
mod tests;

pub use cf_html::{CfHtml, build_cf_html};
pub use html::{html_to_markdown, html_to_text};
pub use json::to_json;
pub use lines::remove_line_breaks;
pub use preview::preview;
pub use temp_file::{FileKind, LocalTime, is_expired, temp_file_name};

/// Largest text (and `HTML Format` data) that is converted or collected, in bytes of UTF-8.
pub const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;

const UTF8_BOM: &str = "\u{FEFF}";

/// A paste format, in popup order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    PlainText,
    Markdown,
    Json,
    NoLineBreaks,
    TextFile,
    HtmlFile,
    PngFile,
}

impl Format {
    pub const ALL: [Format; 7] = [
        Format::PlainText,
        Format::Markdown,
        Format::Json,
        Format::NoLineBreaks,
        Format::TextFile,
        Format::HtmlFile,
        Format::PngFile,
    ];
}

/// What the clipboard holds. `Debug` prints sizes only.
#[derive(Clone, Copy, Default)]
pub struct Input<'a> {
    /// Unicode text, if any.
    pub text: Option<&'a str>,
    /// Raw `HTML Format` (CF_HTML) data, if any.
    pub html: Option<&'a [u8]>,
    pub has_image: bool,
    /// Private content never becomes a file.
    pub private: bool,
}

impl Input<'_> {
    /// Whether the text or HTML is over [`MAX_TEXT_BYTES`], which hides its formats.
    pub fn is_too_large(&self) -> bool {
        self.text.is_some_and(|t| t.len() > MAX_TEXT_BYTES)
            || self.html.is_some_and(|h| h.len() > MAX_TEXT_BYTES)
    }

    fn offers(&self, format: Format) -> bool {
        let text = self.text.filter(|t| !t.is_empty());
        let html = self.html.filter(|h| !h.is_empty());
        let small_text = text.filter(|t| t.len() <= MAX_TEXT_BYTES);
        let small_html = html.filter(|h| h.len() <= MAX_TEXT_BYTES);
        match format {
            // Text wins over HTML, so oversized text is not replaced by the HTML rendering.
            Format::PlainText => small_text.is_some() || (text.is_none() && small_html.is_some()),
            Format::Markdown => small_html.is_some(),
            Format::Json => small_text.is_some(),
            Format::NoLineBreaks => small_text.is_some_and(|t| t.contains(['\r', '\n'])),
            Format::TextFile => !self.private && small_text.is_some(),
            Format::HtmlFile => !self.private && small_html.is_some(),
            Format::PngFile => !self.private && self.has_image,
        }
    }
}

impl fmt::Debug for Input<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Input")
            .field("text_bytes", &self.text.map(str::len))
            .field("html_bytes", &self.html.map(<[u8]>::len))
            .field("has_image", &self.has_image)
            .field("private", &self.private)
            .finish()
    }
}

/// The result of a conversion. `Debug` prints sizes only.
#[derive(Clone, PartialEq, Eq)]
pub enum Output {
    /// Put this on the clipboard as text. Generated text uses CRLF line breaks.
    Text(String),
    /// Write these bytes to a temporary file and put the file on the clipboard.
    File { kind: FileKind, contents: Vec<u8> },
    /// The caller encodes the clipboard image as PNG; no pixels pass through this crate.
    ImageFile,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Output::Text(text) => write!(f, "Text({} bytes)", text.len()),
            Output::File { kind, contents } => {
                write!(f, "File({kind:?}, {} bytes)", contents.len())
            }
            Output::ImageFile => f.write_str("ImageFile"),
        }
    }
}

/// Why nothing was produced. No variant carries clipboard content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum ConvertError {
    #[error("the format is not available for this content")]
    NotAvailable,
    #[error("text is too large")]
    TooLarge,
    #[error("the content is nested too deeply or is too complex")]
    TooComplex,
}

/// The formats valid for this content, in popup order.
pub fn available_formats(input: &Input<'_>) -> Vec<Format> {
    Format::ALL
        .into_iter()
        .filter(|format| input.offers(*format))
        .collect()
}

/// Converts the clipboard content to one format.
pub fn convert(format: Format, input: &Input<'_>) -> Result<Output, ConvertError> {
    if !input.offers(format) {
        return Err(if input.is_too_large() {
            ConvertError::TooLarge
        } else {
            ConvertError::NotAvailable
        });
    }
    let text = input.text.filter(|t| !t.is_empty());
    let html = || input.html.map(CfHtml::parse).unwrap_or_default();
    match format {
        Format::PlainText => Ok(Output::Text(match text {
            Some(text) => text.to_owned(),
            None => capped(crlf(&html_to_text(&html().fragment)?))?,
        })),
        Format::Markdown => {
            let markdown = crlf(&html_to_markdown(&html().fragment)?);
            capped(markdown).map(Output::Text)
        }
        Format::Json => to_json(text.unwrap_or_default()).map(Output::Text),
        Format::NoLineBreaks => remove_line_breaks(text.unwrap_or_default()).map(Output::Text),
        Format::TextFile => Ok(Output::File {
            kind: FileKind::Text,
            contents: text.unwrap_or_default().as_bytes().to_vec(),
        }),
        Format::HtmlFile => capped(html_file(&html())).map(|document| Output::File {
            kind: FileKind::Html,
            contents: document.into_bytes(),
        }),
        Format::PngFile => Ok(Output::ImageFile),
    }
}

/// The document with a BOM, so that it is read as UTF-8 whatever its `meta` tag claims.
fn html_file(html: &CfHtml) -> String {
    let document = html.document.trim_start_matches(UTF8_BOM);
    let is_document = document
        .as_bytes()
        .windows(5)
        .any(|w| w.eq_ignore_ascii_case(b"<html"));
    let document = if is_document {
        document.to_owned()
    } else {
        format!(
            "<!DOCTYPE html>\r\n<html><head><meta charset=\"utf-8\"></head><body>\r\n\
             {document}\r\n</body></html>\r\n"
        )
    };
    format!("{UTF8_BOM}{document}")
}

/// Refuses a result over [`MAX_TEXT_BYTES`].
fn capped(result: String) -> Result<String, ConvertError> {
    if result.len() > MAX_TEXT_BYTES {
        return Err(ConvertError::TooLarge);
    }
    Ok(result)
}

/// Turns the `\n` of generated text into the Windows clipboard convention.
fn crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}
