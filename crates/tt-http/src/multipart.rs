//! `multipart/form-data` (RFC 7578) as browsers write it (WHATWG HTML, "multipart/form-data
//! encoding algorithm"). Nothing here opens a file: the body is a list of segments, and the
//! caller puts its open files where the file segments are.

mod mime;
mod reader;

pub use mime::content_type_of;
pub use reader::Reader;

use thiserror::Error;

use crate::assemble::{Part, PartValue, Wire};
use crate::mask::Marked;

/// The largest request body.
pub const MAX_BODY: u64 = 2 * 1024 * 1024 * 1024;
/// How much of a body `Sent` shows.
const MAX_PREVIEW: usize = 1024 * 1024;
/// Chrome's form: the boundary must not say which app sends.
const PREFIX: &str = "----WebKitFormBoundary";

/// Why a body can't be made. No variant carries content.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum MultipartError {
    #[error("The multipart boundary is not valid.")]
    Boundary,
    #[error("A field holds the multipart boundary.")]
    BoundaryInValue,
    #[error("A header value has a line break after variables are filled in: Content-Type.")]
    ContentType,
    #[error("The number of files does not match the body.")]
    FileCount,
    #[error("That file is larger than 2 GB.")]
    TooLarge,
}

/// A boundary of 38 characters; `random` must be new for each Send.
pub fn boundary(random: [u8; 16]) -> String {
    const ALPHABET: &[u8; 62] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let tail = random
        .iter()
        .map(|byte| char::from(ALPHABET[usize::from(*byte) % ALPHABET.len()]));
    PREFIX.chars().chain(tail).collect()
}

/// RFC 2046: 1 to 70 characters of its set, not ending with a space.
pub fn is_boundary(text: &str) -> bool {
    (1..=70).contains(&text.len())
        && !text.ends_with(' ')
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"'()+_,-./:=? ".contains(&b))
}

/// The boundary the body of `wire` must use: the one its `Content-Type` names (it may be typed),
/// else the one of the Send.
pub fn boundary_of(wire: &Wire) -> String {
    wire.headers
        .iter()
        .find(|header| header.is("Content-Type"))
        .and_then(|header| parameter(header.value.expose()))
        .filter(|found| is_boundary(found))
        .unwrap_or_else(|| wire.boundary.clone())
}

fn parameter(content_type: &str) -> Option<String> {
    content_type.split(';').skip(1).find_map(|parameter| {
        let (name, value) = parameter.split_once('=')?;
        name.trim()
            .eq_ignore_ascii_case("boundary")
            .then(|| value.trim().trim_matches('"').to_owned())
    })
}

/// The paths of the file parts as written, in the order [`layout`] wants their lengths.
pub fn file_paths(parts: &[Part]) -> impl Iterator<Item = &Marked> {
    parts.iter().filter_map(|part| match &part.value {
        PartValue::File(path) => Some(path),
        PartValue::Text(_) => None,
    })
}

#[derive(Clone, PartialEq, Eq)]
pub enum Segment {
    Bytes(Vec<u8>),
    /// The whole of the file with this index in [`file_paths`].
    File {
        index: usize,
        length: u64,
    },
}

/// A body ready to be sent. Its bytes hold secrets: `Debug` shows only sizes.
#[derive(Clone, PartialEq, Eq)]
pub struct Layout {
    pub segments: Vec<Segment>,
    /// The exact `Content-Length`.
    pub length: u64,
}

impl std::fmt::Debug for Layout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Layout({} bytes)", self.length)
    }
}

enum Piece {
    Text(Marked),
    File(usize),
}

/// `file_lengths` are the sizes of the opened files, in the order of [`file_paths`].
pub fn layout(
    parts: &[Part],
    boundary: &str,
    file_lengths: &[u64],
) -> Result<Layout, MultipartError> {
    if file_paths(parts).count() != file_lengths.len() {
        return Err(MultipartError::FileCount);
    }
    let mut segments = Vec::new();
    let mut length = 0u64;
    for piece in pieces(parts, boundary)? {
        let (segment, size) = match piece {
            Piece::Text(text) => {
                let size = text.len() as u64;
                (Segment::Bytes(text.expose().as_bytes().to_vec()), size)
            }
            Piece::File(index) => {
                let size = file_lengths[index];
                (
                    Segment::File {
                        index,
                        length: size,
                    },
                    size,
                )
            }
        };
        length = length.saturating_add(size);
        segments.push(segment);
    }
    if length > MAX_BODY {
        return Err(MultipartError::TooLarge);
    }
    Ok(Layout { segments, length })
}

/// The body as `Sent` shows it: secrets masked, a file as `<name, N bytes>`, at most 1 MB.
/// The second value says whether it was cut.
pub fn preview(
    parts: &[Part],
    boundary: &str,
    file_lengths: &[u64],
) -> Result<(String, bool), MultipartError> {
    let paths: Vec<&Marked> = file_paths(parts).collect();
    if paths.len() != file_lengths.len() {
        return Err(MultipartError::FileCount);
    }
    let mut out = String::new();
    for piece in pieces(parts, boundary)? {
        match piece {
            Piece::Text(text) => out.push_str(&text.masked()),
            Piece::File(index) => {
                let name = file_name(paths[index]).masked();
                out.push_str(&format!("<{name}, {} bytes>", file_lengths[index]));
            }
        }
        if out.len() > MAX_PREVIEW {
            let mut end = MAX_PREVIEW;
            while !out.is_char_boundary(end) {
                end -= 1;
            }
            out.truncate(end);
            return Ok((out, true));
        }
    }
    Ok((out, false))
}

/// Text next to text is one piece.
fn pieces(parts: &[Part], boundary: &str) -> Result<Vec<Piece>, MultipartError> {
    if !is_boundary(boundary) {
        return Err(MultipartError::Boundary);
    }
    let delimiter = format!("--{boundary}");
    let mut pieces = Vec::new();
    let mut text = Marked::default();
    let mut files = 0;
    for part in parts {
        text.push_str(&delimiter);
        text.push_str("\r\nContent-Disposition: form-data; name=\"");
        text.push(&part.name.map(escape));
        let content_type = part.content_type.as_ref().filter(|typed| !typed.is_empty());
        if content_type.is_some_and(|typed| typed.expose().contains(['\r', '\n', '\0'])) {
            return Err(MultipartError::ContentType);
        }
        match &part.value {
            PartValue::Text(value) => {
                text.push_str("\"\r\n");
                if let Some(typed) = content_type {
                    push_type(&mut text, typed);
                }
                text.push_str("\r\n");
                if value.expose().contains(&delimiter) {
                    return Err(MultipartError::BoundaryInValue);
                }
                text.push(value);
            }
            PartValue::File(path) => {
                let name = file_name(path);
                text.push_str("\"; filename=\"");
                text.push(&name.map(escape));
                text.push_str("\"\r\n");
                match content_type {
                    Some(typed) => push_type(&mut text, typed),
                    None => push_type(&mut text, &Marked::plain(content_type_of(name.expose()))),
                }
                text.push_str("\r\n");
                pieces.push(Piece::Text(std::mem::take(&mut text)));
                pieces.push(Piece::File(files));
                files += 1;
            }
        }
        text.push_str("\r\n");
    }
    text.push_str(&delimiter);
    text.push_str("--\r\n");
    pieces.push(Piece::Text(text));
    Ok(pieces)
}

fn push_type(text: &mut Marked, content_type: &Marked) {
    text.push_str("Content-Type: ");
    text.push(content_type);
    text.push_str("\r\n");
}

/// What browsers escape in field and file names; everything else, non-ASCII included, goes out
/// as UTF-8 (RFC 7578 forbids `filename*`).
fn escape(text: &str) -> String {
    text.replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// The last component of a path as written.
fn file_name(path: &Marked) -> Marked {
    let text = path.expose();
    let start = text.rfind(['/', '\\']).map_or(0, |at| at + 1);
    path.slice(start..text.len())
}

#[cfg(test)]
mod tests;
