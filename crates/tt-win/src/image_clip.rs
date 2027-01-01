//! Putting a picture on the clipboard: registered `PNG` and `CF_DIB`.
//!
//! `CF_DIB` here is 32-bit `BI_RGB`, whose high byte is "not used" (Microsoft Learn,
//! `BITMAPV5HEADER`), so it cannot carry transparency. Transparent parts are therefore laid on
//! white and the fourth byte is 255, for readers that take it as alpha anyway. `PNG` keeps the
//! alpha, and readers that care about it take `PNG`, which is offered first.

use std::io;

use tt_core::capture::Picture;
use tt_core::capture::picture::BYTES_PER_PIXEL;

use crate::clipboard::{self, ClipboardError, Item, Privacy, Retention};
use crate::png_file;

/// Above this many pixels only `PNG` is offered.
pub const MAX_DIB_PIXELS: u64 = 40_000_000;
/// For the whole write; encoding happens before it.
const WRITE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const HEADER: usize = 40;

#[derive(Debug, thiserror::Error)]
pub enum CopyError {
    /// [`ClipboardError::Busy`] means the old content is still there.
    #[error(transparent)]
    Clipboard(#[from] ClipboardError),
    #[error("couldn't encode the picture")]
    Encode(#[source] io::Error),
    #[error("not enough memory for the picture")]
    Memory,
}

/// What was put on the clipboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    PngAndBitmap,
    /// The picture is above [`MAX_DIB_PIXELS`].
    PngOnly,
}

/// Replaces the clipboard with the picture. Everything is encoded and allocated before the
/// clipboard is emptied. [`Retention::Normal`] is an ordinary copy; [`Retention::Temporary`]
/// keeps it out of history and cloud (tests). Blocks: call it on a worker thread.
pub fn copy(picture: &Picture, retention: Retention) -> Result<Copied, CopyError> {
    let (items, copied) = prepare(picture)?;
    clipboard::write(items, retention, &Privacy::default(), None, WRITE_TIMEOUT)?;
    Ok(copied)
}

/// As [`copy`], with the file the picture is in as well, so that it can also be pasted as a
/// file.
pub fn copy_with_file(
    picture: &Picture,
    file: std::path::PathBuf,
    retention: Retention,
) -> Result<Copied, CopyError> {
    let (mut items, copied) = prepare(picture)?;
    items.push(Item::Files(vec![file]));
    clipboard::write(items, retention, &Privacy::default(), None, WRITE_TIMEOUT)?;
    Ok(copied)
}

fn prepare(picture: &Picture) -> Result<(Vec<Item>, Copied), CopyError> {
    let png = png_file::encode_picture(picture).map_err(CopyError::Encode)?;
    let mut items = vec![Item::Png(png)];
    if !fits_dib(picture.width(), picture.height()) {
        return Ok((items, Copied::PngOnly));
    }
    items.push(Item::Dib(dib(picture)?));
    Ok((items, Copied::PngAndBitmap))
}

fn fits_dib(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) <= MAX_DIB_PIXELS
}

/// A bottom-up 32-bit packed DIB, laid on white.
fn dib(picture: &Picture) -> Result<Vec<u8>, CopyError> {
    // 32-bit rows need no padding.
    let stride = picture.width() as usize * BYTES_PER_PIXEL;
    let pixels = picture.bgra().len();
    let size = u32::try_from(pixels).map_err(|_| CopyError::Memory)?;
    let mut out = Vec::new();
    out.try_reserve_exact(HEADER + pixels)
        .map_err(|_| CopyError::Memory)?;
    for value in [HEADER as u32, picture.width(), picture.height()] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&[0; 4]); // BI_RGB
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for row in picture.bgra().chunks_exact(stride.max(1)).rev() {
        for pixel in row.as_chunks::<BYTES_PER_PIXEL>().0 {
            let alpha = u32::from(pixel[3]);
            let on_white = |channel: u8| {
                // At most 255.
                ((u32::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8
            };
            out.extend_from_slice(&[
                on_white(pixel[0]),
                on_white(pixel[1]),
                on_white(pixel[2]),
                255,
            ]);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests;
