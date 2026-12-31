//! The joined rows, kept in bands so that growing never copies the whole picture, each with
//! the view row it was taken from.

use super::super::picture::{BYTES_PER_PIXEL, Picture};
use super::report::OutOfMemory;
use super::signature::row;

const BAND_ROWS: usize = 256;

#[derive(Debug)]
pub(super) struct Canvas {
    stride: usize,
    bands: Vec<Vec<u8>>,
    /// For each row, the row of the frame it came from.
    from: Vec<u32>,
}

impl Canvas {
    /// A canvas holding the whole first frame.
    pub(super) fn new(first: &Picture) -> Self {
        let mut canvas = Self {
            stride: first.width() as usize * BYTES_PER_PIXEL,
            bands: Vec::new(),
            from: Vec::new(),
        };
        for y in 0..first.height() as usize {
            canvas.set(y, row(first, y), y);
        }
        canvas
    }

    pub(super) fn rows(&self) -> usize {
        self.from.len()
    }

    pub(super) fn source(&self, at: usize) -> Option<usize> {
        self.from.get(at).map(|&y| y as usize)
    }

    pub(super) fn row(&self, at: usize) -> &[u8] {
        let start = (at % BAND_ROWS) * self.stride;
        &self.bands[at / BAND_ROWS][start..start + self.stride]
    }

    pub(super) fn row_mut(&mut self, at: usize) -> &mut [u8] {
        let start = (at % BAND_ROWS) * self.stride;
        &mut self.bands[at / BAND_ROWS][start..start + self.stride]
    }

    /// Writes row `at`, which came from row `view` of a frame. Rows up to `at` that do not
    /// exist yet are added.
    pub(super) fn set(&mut self, at: usize, pixels: &[u8], view: usize) {
        while self.rows() <= at {
            if self.rows().is_multiple_of(BAND_ROWS) {
                self.bands.push(Vec::with_capacity(BAND_ROWS * self.stride));
            }
            if let Some(band) = self.bands.last_mut() {
                band.resize(band.len() + self.stride, 0);
            }
            self.from.push(0);
        }
        self.row_mut(at).copy_from_slice(pixels);
        // A view is far lower than `u32::MAX`.
        self.from[at] = u32::try_from(view).unwrap_or(u32::MAX);
    }

    pub(super) fn truncate(&mut self, rows: usize) {
        if rows >= self.rows() {
            return;
        }
        self.from.truncate(rows);
        self.bands.truncate(rows.div_ceil(BAND_ROWS));
        if let Some(band) = self.bands.last_mut() {
            let whole = rows.saturating_sub(1) / BAND_ROWS * BAND_ROWS;
            band.truncate((rows - whole) * self.stride);
        }
    }

    /// The rows followed by `tail`, freeing each band as soon as it is copied.
    pub(super) fn into_bytes(self, tail: &[u8]) -> Result<Vec<u8>, OutOfMemory> {
        let mut out = reserve(self.rows() * self.stride + tail.len())?;
        for band in self.bands {
            out.extend_from_slice(&band);
        }
        out.extend_from_slice(tail);
        Ok(out)
    }
}

/// An empty buffer with room for `length` bytes.
fn reserve(length: usize) -> Result<Vec<u8>, OutOfMemory> {
    #[cfg(test)]
    if FAIL.get() {
        return Err(OutOfMemory);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(length).map_err(|_| OutOfMemory)?;
    Ok(out)
}

// Makes the whole picture's allocation fail on this thread.
#[cfg(test)]
thread_local!(pub(in crate::capture) static FAIL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
