//! Bytes to text and back: encodings, line endings, limits.

use std::fs::OpenOptions;
use std::io::{self, Read};
use std::ops::Range;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;

/// Limit of one side, for file bytes and for decoded text.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const UTF16_LE_BOM: &[u8] = &[0xFF, 0xFE];
const UTF16_BE_BOM: &[u8] = &[0xFE, 0xFF];
/// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`: reading never blocks another program.
const SHARE_ALL: u32 = 0x7;

/// The encoding of an opened file, kept for saving.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Encoding {
    /// UTF-8 without a byte order mark.
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
}

/// Why text was not taken. The messages are the ones shown to the user.
#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("That's too large. The limit is 16 MB.")]
    TooLarge,
    #[error("This file isn't readable text. Use UTF-8, or UTF-16 with a byte order mark.")]
    Unreadable,
    #[error("Couldn't open the file.")]
    Open(#[source] io::Error),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Decoded {
    pub text: String,
    pub encoding: Encoding,
}

/// Refuses text that is over the limit, for example a paste.
pub fn check_size(text: &str) -> Result<(), TextError> {
    if text.len() > MAX_BYTES {
        return Err(TextError::TooLarge);
    }
    Ok(())
}

/// Decodes a file's bytes. There is no lossy decoding.
pub fn decode(mut bytes: Vec<u8>) -> Result<Decoded, TextError> {
    if bytes.len() > MAX_BYTES {
        return Err(TextError::TooLarge);
    }
    let (text, encoding) = if bytes.starts_with(UTF16_LE_BOM) {
        (utf16(&bytes[2..], u16::from_le_bytes)?, Encoding::Utf16Le)
    } else if bytes.starts_with(UTF16_BE_BOM) {
        (utf16(&bytes[2..], u16::from_be_bytes)?, Encoding::Utf16Be)
    } else {
        let encoding = if bytes.starts_with(UTF8_BOM) {
            bytes.drain(..UTF8_BOM.len());
            Encoding::Utf8Bom
        } else {
            Encoding::Utf8
        };
        let text = String::from_utf8(bytes).map_err(|_| TextError::Unreadable)?;
        (text, encoding)
    };
    if text.contains('\0') {
        return Err(TextError::Unreadable);
    }
    check_size(&text)?;
    Ok(Decoded { text, encoding })
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Result<String, TextError> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return Err(TextError::Unreadable);
    }
    let mut text = String::with_capacity(pairs.len());
    for decoded in char::decode_utf16(pairs.iter().map(|pair| unit(*pair))) {
        text.push(decoded.map_err(|_| TextError::Unreadable)?);
        // UTF-8 can be 1.5 times as long as UTF-16: stop before growing further.
        if text.len() > MAX_BYTES {
            return Err(TextError::TooLarge);
        }
    }
    Ok(text)
}

/// The bytes to save, in the encoding and with the byte order mark the text was read with.
pub fn encode(text: &str, encoding: Encoding) -> Vec<u8> {
    let utf16 = |bom: &[u8], unit: fn(u16) -> [u8; 2]| {
        let mut bytes = Vec::with_capacity(bom.len() + text.len() * 2);
        bytes.extend_from_slice(bom);
        bytes.extend(text.encode_utf16().flat_map(unit));
        bytes
    };
    match encoding {
        Encoding::Utf8 => text.as_bytes().to_vec(),
        Encoding::Utf8Bom => [UTF8_BOM, text.as_bytes()].concat(),
        Encoding::Utf16Le => utf16(UTF16_LE_BOM, u16::to_le_bytes),
        Encoding::Utf16Be => utf16(UTF16_BE_BOM, u16::to_be_bytes),
    }
}

/// Opens read-only, reads once and closes. Blocks: call it on a worker thread.
pub fn read_file(path: &Path) -> Result<Decoded, TextError> {
    let file = OpenOptions::new()
        .read(true)
        .share_mode(SHARE_ALL)
        .open(path)
        .map_err(TextError::Open)?;
    let metadata = file.metadata().map_err(TextError::Open)?;
    // a device or a pipe can block for ever
    if !metadata.is_file() {
        return Err(TextError::Open(io::ErrorKind::InvalidInput.into()));
    }
    if metadata.len() > MAX_BYTES as u64 {
        return Err(TextError::TooLarge);
    }
    let mut bytes = Vec::with_capacity(metadata.len() as usize + 1);
    // the file can grow while it is read
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(TextError::Open)?;
    decode(bytes)
}

/// A line break. Only `\n` ends a line; a `\r` before it belongs to the break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineEnding {
    CrLf,
    Lf,
}

impl LineEnding {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CrLf => "\r\n",
            Self::Lf => "\n",
        }
    }
}

/// The first line break of `text`; CRLF if there is none.
pub fn first_line_ending(text: &str) -> LineEnding {
    match text.find('\n') {
        Some(at) if !text[..at].ends_with('\r') => LineEnding::Lf,
        _ => LineEnding::CrLf,
    }
}

/// Where the lines of a text are. Empty text has no line; a final line break opens none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LineIndex {
    /// Byte offset of each line start, then the length of the text.
    bounds: Vec<usize>,
}

impl LineIndex {
    pub fn new(text: &str) -> Self {
        let mut bounds = vec![0];
        bounds.extend(text.match_indices('\n').map(|(at, _)| at + 1));
        if bounds.last() != Some(&text.len()) {
            bounds.push(text.len());
        }
        Self { bounds }
    }

    pub fn len(&self) -> usize {
        self.bounds.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The bytes of line `line` (0-based) without its line break, and the break if it has one.
    /// `text` is the text the index was built from.
    pub fn line(&self, text: &str, line: usize) -> Option<(Range<usize>, Option<LineEnding>)> {
        let start = *self.bounds.get(line)?;
        let end = *self.bounds.get(line + 1)?;
        let whole = text.get(start..end)?;
        let (content, ending) = if let Some(content) = whole.strip_suffix("\r\n") {
            (content, Some(LineEnding::CrLf))
        } else if let Some(content) = whole.strip_suffix('\n') {
            (content, Some(LineEnding::Lf))
        } else {
            (whole, None)
        };
        Some((start..start + content.len(), ending))
    }
}

#[cfg(test)]
mod tests;
