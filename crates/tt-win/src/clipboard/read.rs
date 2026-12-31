//! Reading what is on the clipboard.

use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use super::format::{DIB, DIB_V5, FILES, UNICODE_TEXT};
use super::formats::register_format;
use super::open::OpenedClipboard;
use super::privacy::Privacy;
use super::{ClipboardError, sequence_number, worker};

/// An image as the clipboard offers it.
pub struct ImageData {
    /// The registered `PNG` format.
    pub png: Option<Vec<u8>>,
    /// `CF_DIB`, or `CF_DIBV5` when there is no `CF_DIB`.
    pub dib: Option<Vec<u8>>,
}

impl ImageData {
    pub fn to_png(&self) -> Result<Vec<u8>, crate::imaging::ImageError> {
        match (&self.png, &self.dib) {
            (Some(png), _) => Ok(png.clone()),
            (None, Some(dib)) => crate::imaging::dib_to_png(dib),
            (None, None) => Err(crate::imaging::ImageError::Invalid),
        }
    }
}

/// One consistent view of the clipboard.
pub struct Content {
    pub sequence: u32,
    /// All format ids present, including synthesized ones.
    pub formats: Vec<u32>,
    pub privacy: Privacy,
    pub text: Option<String>,
    /// The raw `HTML Format` bytes, header included.
    pub html: Option<Vec<u8>>,
    pub image: Option<ImageData>,
    pub files: Vec<PathBuf>,
}

impl Content {
    pub fn is_empty(&self) -> bool {
        self.formats.is_empty()
    }
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content")
            .field("sequence", &self.sequence)
            .field("formats", &self.formats)
            .field("private", &self.privacy.is_private())
            .field("text_bytes", &self.text.as_ref().map(String::len))
            .field("html_bytes", &self.html.as_ref().map(Vec::len))
            .field("has_image", &self.image.is_some())
            .field("files", &self.files.len())
            .finish()
    }
}

fn utf16_until_nul(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Paths in a `DROPFILES` block.
pub(crate) fn parse_drop_files(bytes: &[u8]) -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let word = |at: usize| {
        bytes
            .get(at..at + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let (Some(start), Some(wide)) = (word(0), word(16)) else {
        return Vec::new();
    };
    let Some(list) = bytes.get(start as usize..) else {
        return Vec::new();
    };
    // Narrow lists use the ANSI code page; every current program writes wide ones.
    if wide == 0 {
        return Vec::new();
    }
    let units: Vec<u16> = list
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect();
    units
        .split(|&u| u == 0)
        .take_while(|path| !path.is_empty())
        .map(|path| PathBuf::from(std::ffi::OsString::from_wide(path)))
        .collect()
}

fn read_open(clipboard: &OpenedClipboard) -> Content {
    let formats = clipboard.formats();
    let get = |id: u32| {
        if formats.contains(&id) {
            clipboard.bytes(id)
        } else {
            None
        }
    };
    let png = get(register_format("PNG"));
    let dib = get(DIB).or_else(|| get(DIB_V5));
    Content {
        sequence: sequence_number(),
        privacy: Privacy::read(clipboard, &formats),
        text: get(UNICODE_TEXT).map(|b| utf16_until_nul(&b)),
        html: get(register_format("HTML Format")),
        image: (png.is_some() || dib.is_some()).then_some(ImageData { png, dib }),
        files: get(FILES).map(|b| parse_drop_files(&b)).unwrap_or_default(),
        formats,
    }
}

/// Reads text, HTML, image and file list in one opening of the clipboard.
pub fn read(timeout: Duration) -> Result<Content, ClipboardError> {
    worker::run(timeout, |_| {
        let clipboard = OpenedClipboard::open()?;
        // text that is too large must not look like no text
        if clipboard.formats().contains(&UNICODE_TEXT)
            && clipboard.size(UNICODE_TEXT) > super::SIZE_LIMIT
        {
            return Err(ClipboardError::TooLarge);
        }
        Ok(read_open(&clipboard))
    })
}
