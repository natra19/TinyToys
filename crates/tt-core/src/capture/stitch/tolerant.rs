//! Matching of frames that were rasterised again: nearly equal pixels, only at the distance a
//! position source measured.

use std::ops::Range;

use super::super::picture::{BYTES_PER_PIXEL, Picture};
use super::matcher::{Found, MIN_EVIDENCE, fixed_rows, side};
use super::signature::row;

/// Largest difference of a colour channel.
const CHANNEL: u8 = 8;
/// Fewer than one pixel in this many may differ at all.
const SHARE: usize = 50;

fn near(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b).all(|(&p, &q)| p.abs_diff(q) <= CHANNEL)
}

/// Differing pixels over the overlap at `dy`, or `None` when the frames do not match there.
fn differing(
    old: &Picture,
    new: &Picture,
    columns: &Range<usize>,
    overlap: Range<usize>,
    dy: isize,
) -> Option<usize> {
    let limit = overlap.len() * columns.len() / BYTES_PER_PIXEL / SHARE;
    let (mut count, mut informative) = (0, 0);
    for y in overlap {
        let a = &row(new, y)[columns.clone()];
        let b = &row(old, y.wrapping_add_signed(dy))[columns.clone()];
        if a != b {
            if !near(a, b) {
                return None;
            }
            let (p, _) = a.as_chunks::<BYTES_PER_PIXEL>();
            let (q, _) = b.as_chunks::<BYTES_PER_PIXEL>();
            count += p.iter().zip(q).filter(|(p, q)| p != q).count();
            if count >= limit {
                return None;
            }
        }
        informative += usize::from(y > 0 && !near(a, &row(new, y - 1)[columns.clone()]));
    }
    (informative >= MIN_EVIDENCE).then_some(count)
}

/// The offset within `slack` of `expected` at which the frames are nearly equal, if one is
/// clearly the best.
pub(super) fn find(
    old: &Picture,
    new: &Picture,
    margin: usize,
    expected: f64,
    slack: f64,
) -> Option<Found> {
    let width = old.width() as usize;
    let height = old.height() as usize;
    let side = side(margin, width);
    let columns = side * BYTES_PER_PIXEL..(width - side) * BYTES_PER_PIXEL;
    let same = |y| near(&row(old, y)[columns.clone()], &row(new, y)[columns.clone()]);
    let (header, footer) = fixed_rows(height, same).unwrap_or((0, 0));
    let bottom = height - footer;
    let cap = ((bottom - header) / 4) as f64;
    let from = (expected - slack).max(-cap).ceil() as isize;
    let to = (expected + slack).min(cap).floor() as isize;
    let mut passing: Vec<(usize, isize)> = (from..=to)
        .filter_map(|dy| {
            let start = header.saturating_add_signed((-dy).max(0));
            let end = bottom.saturating_add_signed((-dy).min(0));
            differing(old, new, &columns, start..end, dy).map(|count| (count, dy))
        })
        .collect();
    passing.sort_unstable();
    let &(count, dy) = passing.first()?;
    if passing
        .get(1)
        .is_some_and(|&(next, _)| next <= 2 * count + 8)
    {
        return None;
    }
    Some(Found {
        dy,
        header,
        footer,
        clean: header.saturating_add_signed((-dy).max(0))
            ..bottom.saturating_add_signed((-dy).min(0)),
        late: Vec::new(),
        floating: Vec::new(),
        still: vec![false; width],
        repeats: false,
        tolerant: true,
    })
}
