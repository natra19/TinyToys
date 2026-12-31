//! Reading and writing the TOML files of a collection, keeping comments and unknown fields.
//!
//! A save parses the file as it is, changes only the fields that differ from what it held, and
//! parses the result again before it is written.

mod decode;
pub(crate) mod disk;
mod encode;
mod merge;
mod text;

use toml_edit::{Document, DocumentMut, Table};

pub use decode::literal_secret_headers;
use decode::{Bad, Reader};

use super::limits::Over;
use crate::model::{Auth, Collection, Environment, FORMAT, Folder, Request, SecretValue};
use crate::vars;

/// Why a file was not read or not written. `Debug` and `Display` hold no content of the file
/// except what the TOML parser names in `reason`; keep `reason` out of logs.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum FileError {
    #[error("Line {line}, column {column}: {reason}")]
    Invalid {
        line: usize,
        column: usize,
        reason: String,
    },
    #[error(
        "This file was written by a newer TinyToys (format {0}). You can send it, but not change it."
    )]
    Newer(u32),
    #[error("a secret would be written into the file")]
    LiteralSecret,
    #[error("the file is larger than 16 MB")]
    TooLarge,
    /// A field or table above [`limits`]: not shown, not rewritten.
    #[error(transparent)]
    Limit(#[from] Over),
    #[error("the file can't be read")]
    Unreadable,
    /// The written form did not read back as what was meant; nothing is written.
    #[error("the file can't be written without changing its meaning")]
    Unwritable,
}

impl std::fmt::Debug for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid { line, column, .. } => write!(f, "Invalid({line}:{column})"),
            Self::Newer(format) => write!(f, "Newer({format})"),
            Self::LiteralSecret => f.write_str("LiteralSecret"),
            Self::TooLarge => f.write_str("TooLarge"),
            Self::Limit(_) => f.write_str("Limit"),
            Self::Unreadable => f.write_str("Unreadable"),
            Self::Unwritable => f.write_str("Unwritable"),
        }
    }
}

/// A file of a collection.
pub trait FileModel: Clone + PartialEq + private::Codec {}

impl FileModel for Collection {}
impl FileModel for Folder {}
impl FileModel for Request {}
impl FileModel for Environment {}

mod private {
    use super::{Auth, Bad, Reader, Table};

    pub trait Codec: Sized {
        /// `fallback` names a file without `name`.
        #[allow(private_interfaces)]
        fn decode(reader: Reader<'_>, fallback: &str) -> Result<Self, Bad>;
        /// The canonical form: fixed key order, defaults left out.
        fn encode(&self) -> Table;
        fn set_format(&mut self, format: u32);
        fn auth(&self) -> Option<&Auth>;
        fn check(&self) -> Result<(), super::Over>;
    }
}

/// A file as read; `newer` marks a format this version may show and send but never change.
#[derive(Clone, Debug)]
pub struct Parsed<M> {
    pub model: M,
    pub newer: Option<u32>,
}

fn position(text: &str, at: usize) -> (usize, usize) {
    let before = &text.as_bytes()[..at.min(text.len())];
    let line = before.iter().filter(|&&b| b == b'\n').count() + 1;
    let start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |i| i + 1);
    let column = String::from_utf8_lossy(&before[start..]).chars().count() + 1;
    (line, column)
}

fn invalid(text: &str, at: Option<std::ops::Range<usize>>, reason: &str) -> FileError {
    let (line, column) = position(text, at.map_or(0, |span| span.start));
    FileError::Invalid {
        line,
        column,
        reason: reason.to_owned(),
    }
}

/// `text` has LF endings.
fn parse_text<M: FileModel>(text: &str, fallback: &str) -> Result<Parsed<M>, FileError> {
    let document =
        Document::parse(text).map_err(|error| invalid(text, error.span(), error.message()))?;
    let reader = Reader::new(document.as_table());
    let format = reader
        .format()
        .map_err(|bad| invalid(text, bad.span, &bad.reason))?;
    let newer = (format > FORMAT).then_some(format);
    match M::decode(reader, fallback) {
        Ok(mut model) => {
            model.set_format(format);
            Ok(Parsed { model, newer })
        }
        Err(bad) => {
            Err(newer.map_or_else(|| invalid(text, bad.span, &bad.reason), FileError::Newer))
        }
    }
}

pub fn parse<M: FileModel>(bytes: &[u8], fallback: &str) -> Result<Parsed<M>, FileError> {
    let (text, _) = text::decode(bytes)?;
    let parsed: Parsed<M> = parse_text(&text, fallback)?;
    parsed.model.check()?;
    Ok(parsed)
}

/// A literal in a secret field may stay where a hand wrote it, but is never put there.
fn check_secrets(new: Option<&Auth>, old: Option<&Auth>) -> Result<(), FileError> {
    let literals = |auth: Option<&Auth>| -> Vec<String> {
        auth.map(secret_fields)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                SecretValue::Template(text)
                    if !text.is_empty() && vars::references(text).is_empty() =>
                {
                    Some(text.clone())
                }
                _ => None,
            })
            .collect()
    };
    let known = literals(old);
    if literals(new).iter().all(|text| known.contains(text)) {
        Ok(())
    } else {
        Err(FileError::LiteralSecret)
    }
}

fn secret_fields(auth: &Auth) -> Vec<&SecretValue> {
    match auth {
        Auth::Inherit | Auth::None | Auth::ClientCert => Vec::new(),
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => vec![password],
        Auth::Bearer { token } => vec![token],
        Auth::ApiKey { value, .. } => vec![value],
        Auth::OAuth2(oauth) => vec![&oauth.client_secret],
        Auth::Aws {
            access_key,
            secret_key,
            session_token,
            ..
        } => vec![access_key, secret_key, session_token],
    }
}

/// Reads back what is about to be written and compares it with what was meant.
fn verified<M: FileModel>(text: &str, meant: &M, fallback: &str) -> Result<(), FileError> {
    let read: Parsed<M> = parse_text(text, fallback).map_err(|_| FileError::Unwritable)?;
    if read.model == *meant {
        Ok(())
    } else {
        Err(FileError::Unwritable)
    }
}

/// The bytes of a new file.
pub fn render_new<M: FileModel>(model: &M) -> Result<Vec<u8>, FileError> {
    model.check()?;
    check_secrets(model.auth(), None)?;
    bounded(render_unchecked(model)?)
}

fn render_unchecked<M: FileModel>(model: &M) -> Result<Vec<u8>, FileError> {
    let mut meant = model.clone();
    meant.set_format(FORMAT);
    let text = DocumentMut::from(meant.encode()).to_string();
    verified(&text, &meant, "")?;
    Ok(text::encode(text, text::Style::default()))
}

fn bounded(bytes: Vec<u8>) -> Result<Vec<u8>, FileError> {
    if bytes.len() as u64 > super::MAX_FILE {
        Err(FileError::TooLarge)
    } else {
        Ok(bytes)
    }
}

/// The bytes that turn the file `old` into `model`; `None` if it already says so.
pub fn render_update<M: FileModel>(
    old: &[u8],
    model: &M,
    fallback: &str,
) -> Result<Option<Vec<u8>>, FileError> {
    let (old_text, style) = text::decode(old)?;
    let parsed: Parsed<M> = parse_text(&old_text, fallback)?;
    if let Some(format) = parsed.newer {
        return Err(FileError::Newer(format));
    }
    let before = parsed.model;
    before.check()?;
    model.check()?;
    let mut meant = model.clone();
    meant.set_format(FORMAT);
    if meant == before {
        return Ok(None);
    }
    check_secrets(meant.auth(), before.auth())?;
    let mut document: DocumentMut = old_text.parse().map_err(|_| FileError::Unwritable)?;
    merge::merge(document.as_table_mut(), &before.encode(), &meant.encode());
    let text = document.to_string();
    verified(&text, &meant, fallback)?;
    bounded(text::encode(text, style)).map(Some)
}

/// Changes one key of a valid file of this format, leaving the rest as it is.
pub(crate) fn edit(
    old: &[u8],
    change: impl FnOnce(&mut DocumentMut),
) -> Result<Vec<u8>, FileError> {
    let (old_text, style) = text::decode(old)?;
    let mut document: DocumentMut = old_text
        .parse()
        .map_err(|error: toml_edit::TomlError| invalid(&old_text, error.span(), error.message()))?;
    match document.get("format").and_then(|item| item.as_integer()) {
        Some(format) if format > i64::from(FORMAT) => {
            return Err(FileError::Newer(u32::try_from(format).unwrap_or(u32::MAX)));
        }
        Some(_) => {}
        None => return Err(invalid(&old_text, None, "format is missing")),
    }
    change(&mut document);
    bounded(text::encode(document.to_string(), style))
}

/// Sets `name`, keeping what surrounds the value.
pub(crate) fn set_name(document: &mut DocumentMut, name: &str) {
    merge::set_value(document.as_table_mut(), "name", text::string(name));
}

pub(crate) fn set_order(document: &mut DocumentMut, order: &[String]) {
    let array: toml_edit::Array = order.iter().map(|name| text::string(name)).collect();
    merge::set_value(document.as_table_mut(), "order", array.into());
}

/// The text of a request for local data (tabs, history). Unlike a collection file it may hold
/// literal secrets, so it is only kept encrypted or masked. What was typed is kept whatever its
/// size; [`super::limits::check_request`] says whether it is fit to show.
pub(crate) fn request_to_text(request: &Request) -> Result<String, FileError> {
    let bytes = render_unchecked(request)?;
    String::from_utf8(bytes).map_err(|_| FileError::Unwritable)
}

pub(crate) fn request_from_text(text: &str) -> Result<Request, FileError> {
    let (text, _) = text::decode(text.as_bytes())?;
    parse_text::<Request>(&text, "").map(|parsed| parsed.model)
}
