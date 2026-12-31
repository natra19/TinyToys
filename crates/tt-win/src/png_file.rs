//! Writing pictures as PNG, row by row, and saving them without replacing a file.
//!
//! Rows are compressed as they arrive, so a long picture given in bands needs no second copy of
//! its pixels. Nothing here logs a path or a pixel.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use tt_core::capture::Picture;
use tt_core::capture::names::free_name;
use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::temp_names::{PARTIAL_PREFIX, PARTIAL_SUFFIX};

/// Takes the rows of one picture, top first.
pub struct Bands<'a> {
    out: &'a mut dyn Write,
    /// One row in the PNG's channel order.
    row: Vec<u8>,
    rows_left: u32,
}

impl Bands<'_> {
    /// Adds whole rows of BGRA pixels, as [`Picture::bgra`] holds them. Fails for a part of a
    /// row and for more rows than the picture has.
    pub fn write(&mut self, bgra: &[u8]) -> io::Result<()> {
        let stride = self.row.len();
        if !bgra.len().is_multiple_of(stride) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        for source in bgra.chunks_exact(stride) {
            self.rows_left = self
                .rows_left
                .checked_sub(1)
                .ok_or(io::ErrorKind::InvalidInput)?;
            let (to, _) = self.row.as_chunks_mut::<BYTES_PER_PIXEL>();
            let (from, _) = source.as_chunks::<BYTES_PER_PIXEL>();
            for (to, from) in to.iter_mut().zip(from) {
                to.copy_from_slice(&[from[2], from[1], from[0], from[3]]);
            }
            self.out.write_all(&self.row)?;
        }
        Ok(())
    }
}

fn png_error(error: png::EncodingError) -> io::Error {
    match error {
        // Keeps the kind, so that a full disk stays recognisable.
        png::EncodingError::IoError(error) => error,
        other => io::Error::other(other),
    }
}

/// Writes a `width` by `height` PNG to `out`. `feed` must give exactly `height` rows.
fn encode_to(
    out: impl Write,
    width: u32,
    height: u32,
    feed: impl FnOnce(&mut Bands<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let stride = (width as usize)
        .checked_mul(BYTES_PER_PIXEL)
        .filter(|&stride| stride > 0 && height > 0)
        .ok_or(io::ErrorKind::InvalidInput)?;
    let mut encoder = png::Encoder::new(out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(png_error)?;
    let mut stream = writer.stream_writer().map_err(png_error)?;
    let mut bands = Bands {
        out: &mut stream,
        row: vec![0; stride],
        rows_left: height,
    };
    feed(&mut bands)?;
    if bands.rows_left != 0 {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    stream.finish().map_err(png_error)?;
    // Writes the end chunk; dropping the writer would swallow its error.
    writer.finish().map_err(png_error)
}

/// The bytes of a PNG whose rows come from `feed`, for the save dialog's
/// [`crate::file_dialog::SaveTarget::write`] and [`crate::atomic_file::write`].
pub fn encode(
    width: u32,
    height: u32,
    feed: impl FnOnce(&mut Bands<'_>) -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    encode_within(usize::MAX, width, height, feed)
}

fn encode_within(
    limit: usize,
    width: u32,
    height: u32,
    feed: impl FnOnce(&mut Bands<'_>) -> io::Result<()>,
) -> io::Result<Vec<u8>> {
    let mut out = Growing {
        bytes: Vec::new(),
        limit,
        full: false,
    };
    match encode_to(&mut out, width, height, feed) {
        Ok(()) => Ok(out.bytes),
        // The encoder may wrap the buffer's error and lose its kind.
        Err(_) if out.full => Err(io::ErrorKind::OutOfMemory.into()),
        Err(error) => Err(error),
    }
}

/// A buffer whose growth fails with [`io::ErrorKind::OutOfMemory`] instead of ending the app.
struct Growing {
    bytes: Vec<u8>,
    /// Lower than `usize::MAX` only in the test of the failure.
    limit: usize,
    full: bool,
}

impl Write for Growing {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if self.bytes.len().saturating_add(data.len()) > self.limit
            || self.bytes.try_reserve(data.len()).is_err()
        {
            self.full = true;
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        self.bytes.extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// [`encode`] for a picture held in one piece.
pub fn encode_picture(picture: &Picture) -> io::Result<Vec<u8>> {
    encode(picture.width(), picture.height(), |bands| {
        bands.write(picture.bgra())
    })
}

/// Saves a PNG in `folder` (made if missing) as `name`, else `name (2)` and so on, and returns
/// where it went. An existing file is never replaced, also when two saves race, and nothing is
/// left behind after a failure. Blocks: call it on a worker thread.
pub fn save_new(
    folder: &Path,
    name: &str,
    width: u32,
    height: u32,
    feed: impl FnOnce(&mut Bands<'_>) -> io::Result<()>,
) -> io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    // The `\\?\` form, which the rename needs for long paths.
    let full = fs::canonicalize(folder)?;
    // Removed on drop.
    let mut temporary = tempfile::Builder::new()
        .prefix(PARTIAL_PREFIX)
        .suffix(PARTIAL_SUFFIX)
        .tempfile_in(&full)?;
    write_synced(temporary.as_file_mut(), width, height, feed)?;
    let mut refused = HashSet::new();
    loop {
        let candidate = free_name(name, |candidate| {
            refused.contains(candidate) || full.join(candidate).symlink_metadata().is_ok()
        })
        .ok_or(io::ErrorKind::AlreadyExists)?;
        match temporary.persist_noclobber(full.join(&candidate)) {
            Ok(_) => return Ok(folder.join(candidate)),
            // Another save took the name since it was asked about.
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                temporary = error.file;
                refused.insert(candidate);
            }
            Err(error) => return Err(error.error),
        }
    }
}

fn write_synced(
    file: &mut File,
    width: u32,
    height: u32,
    feed: impl FnOnce(&mut Bands<'_>) -> io::Result<()>,
) -> io::Result<()> {
    let mut out = BufWriter::new(&mut *file);
    encode_to(&mut out, width, height, feed)?;
    out.flush()?;
    drop(out);
    file.sync_all()
}

#[cfg(test)]
pub(crate) mod tests;
