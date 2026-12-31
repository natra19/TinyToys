//! The pixels of a capture, as passed between grabbing, editing and output.

use std::sync::atomic::{AtomicU64, Ordering};

/// Bytes of one pixel.
pub const BYTES_PER_PIXEL: usize = 4;

/// 8-bit sRGB pixels in the order blue, green, red, alpha (straight, not premultiplied), rows
/// from the top without padding. `Debug` prints the size only, never pixels.
#[derive(Clone)]
pub struct Picture {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
    revision: u64,
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        (self.width, self.height) == (other.width, other.height) && self.bgra == other.bgra
    }
}

impl Eq for Picture {}

fn next_revision() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Picture {
    /// `None` when the length of `bgra` is not `width * height * 4`.
    pub fn new(width: u32, height: u32, bgra: Vec<u8>) -> Option<Self> {
        let pixels = u64::from(width) * u64::from(height);
        let length = usize::try_from(pixels).ok()?.checked_mul(BYTES_PER_PIXEL)?;
        (bgra.len() == length).then_some(Self {
            width,
            height,
            bgra,
            revision: next_revision(),
        })
    }

    /// Names these pixels for as long as the program runs: no other picture has it, and a
    /// change through [`Picture::bgra_mut`] gives a new one. A clone holds the same pixels and
    /// keeps it. For what is made from the pixels and kept.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn bgra(&self) -> &[u8] {
        &self.bgra
    }

    pub fn bgra_mut(&mut self) -> &mut [u8] {
        self.revision = next_revision();
        &mut self.bgra
    }

    pub fn into_bgra(self) -> Vec<u8> {
        self.bgra
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({}x{})", self.width, self.height)
    }
}

#[cfg(test)]
mod tests;
