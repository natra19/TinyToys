//! The mosaic of a pixelated area. Averaging cell by cell would let a reader who knows the font
//! try texts until the cells match, so the cells carry nothing of the picture: all of them are
//! shades of one mean colour of the whole area, and the shade depends on the place alone.

use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Picture, Rect};

use super::pixels::{self, Span};

/// The furthest a cell goes from the mean, per channel.
const SHADE: u8 = 24;

/// The mean is rounded to this step: the exact one tells a single covered digit from another.
const COARSE: u64 = 32;

/// The rough mean colour (blue, green, red) of the pixels of `area`, which lies on `base`, weighted by
/// their alpha: fully transparent ones do not count. `None` when all are.
pub(super) fn mean(base: &Picture, area: Rect, excluded: &[Rect]) -> Option<[u8; 3]> {
    let stride = base.width() as usize * BYTES_PER_PIXEL;
    let span = Span {
        x: area.origin.x as usize,
        y: area.origin.y as usize,
        width: area.width as usize,
        height: area.height as usize,
    };
    let (mut sum, mut weight) = ([0u64; 3], 0u64);
    for (y, row) in span.rows(stride).enumerate() {
        for (x, pixel) in base.bgra()[row]
            .as_chunks::<BYTES_PER_PIXEL>()
            .0
            .iter()
            .enumerate()
        {
            if excluded.iter().any(|r| {
                r.contains(tt_core::capture::Point {
                    x: area.origin.x + x as i32,
                    y: area.origin.y + y as i32,
                })
            }) {
                continue;
            }
            let alpha = u64::from(pixel[3]);
            weight += alpha;
            for (total, &channel) in sum.iter_mut().zip(pixel) {
                *total += u64::from(channel) * alpha;
            }
        }
    }
    let rough = |mean: u64| ((mean + COARSE / 2) / COARSE * COARSE).min(255) as u8;
    (weight > 0).then(|| sum.map(|total| rough((total + weight / 2) / weight)))
}

/// A scrambled value for the cell in column `i`, row `j` of the picture.
fn scramble(i: u32, j: u32) -> u32 {
    let mut h = i.wrapping_mul(0x9E37_79B1) ^ j.wrapping_add(1).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 13)
}

fn shade(mean: Option<[u8; 3]>, i: u32, j: u32) -> [u8; 4] {
    let Some(mean) = mean else {
        return [0; 4];
    };
    let step = (scramble(i, j) % (2 * u32::from(SHADE) + 1)) as u8;
    // Room is left on both sides, so that white and black areas show cells too.
    let [b, g, r] = mean.map(|c| c.clamp(SHADE, 255 - SHADE) - SHADE + step);
    [b, g, r, 255]
}

/// Fills `span` of a buffer of rows `stride` bytes long. `(x, y)` is the place of its top left
/// pixel on the picture. Cells are squares of side `cell` on a grid fixed to the picture, so they
/// stay put while the area is dragged or resized.
pub(super) fn mosaic(
    bytes: &mut [u8],
    stride: usize,
    span: Span,
    (x, y): (usize, usize),
    cell: usize,
    mean: Option<[u8; 3]>,
) {
    let cells = |from: usize, length: usize| {
        (from / cell..=(from + length - 1) / cell).map(move |i| {
            let start = (i * cell).max(from);
            (
                i as u32,
                start - from,
                ((i + 1) * cell).min(from + length) - start,
            )
        })
    };
    for (j, top, height) in cells(y, span.height) {
        for (i, left, width) in cells(x, span.width) {
            let one = Span {
                x: span.x + left,
                y: span.y + top,
                width,
                height,
            };
            let colour = shade(mean, i, j);
            pixels::for_each(bytes, stride, one, |p| p.copy_from_slice(&colour));
        }
    }
}
