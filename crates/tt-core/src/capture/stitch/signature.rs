//! Row signatures: one hash per row and column group, so that every offset can be tried.

use super::super::picture::{BYTES_PER_PIXEL, Picture};

/// Column groups of a row.
pub(super) const GROUPS: usize = 32;

#[derive(Debug, Default)]
pub(super) struct Signature {
    pub(super) groups: Vec<[u64; GROUPS]>,
    /// Hash of the whole row.
    pub(super) rows: Vec<u64>,
}

/// The pixels of row `y`.
pub(super) fn row(picture: &Picture, y: usize) -> &[u8] {
    let stride = picture.width() as usize * BYTES_PER_PIXEL;
    &picture.bgra()[y * stride..(y + 1) * stride]
}

fn mix(hash: u64, value: u64) -> u64 {
    (hash.rotate_left(5) ^ value).wrapping_mul(0x517c_c1b7_2722_0a95)
}

fn hash(bytes: &[u8]) -> u64 {
    let (chunks, rest) = bytes.as_chunks::<8>();
    let whole = chunks.iter().fold(0, |h, c| mix(h, u64::from_le_bytes(*c)));
    rest.iter().fold(whole, |h, &b| mix(h, u64::from(b)))
}

/// Runs of kept columns as `(group, from, to)`, cut at group borders.
fn ranges(keep: &[bool]) -> Vec<(usize, usize, usize)> {
    let size = keep.len().div_ceil(GROUPS).max(1);
    let mut out = Vec::new();
    for (group, columns) in keep.chunks(size).enumerate() {
        let mut x = 0;
        for run in columns.chunk_by(|a, b| a == b) {
            if run[0] {
                out.push((group, group * size + x, group * size + x + run.len()));
            }
            x += run.len();
        }
    }
    out
}

impl Signature {
    /// Hashes the columns for which `keep` is true.
    pub(super) fn new(picture: &Picture, keep: &[bool]) -> Self {
        let ranges = ranges(keep);
        let height = picture.height() as usize;
        let mut groups = vec![[0u64; GROUPS]; height];
        let mut rows = vec![0u64; height];
        for (y, (cells, whole)) in groups.iter_mut().zip(&mut rows).enumerate() {
            let pixels = row(picture, y);
            for &(g, a, b) in &ranges {
                let part = &pixels[a * BYTES_PER_PIXEL..b * BYTES_PER_PIXEL];
                cells[g] = mix(cells[g], hash(part));
            }
            *whole = cells.iter().fold(0, |h, &v| mix(h, v));
        }
        Self { groups, rows }
    }
}
