//! What makes a join doubtful: repeating content, things that do not scroll, placeholders.

use std::collections::HashMap;
use std::ops::Range;

use super::super::picture::{BYTES_PER_PIXEL, Picture};
use super::canvas::Canvas;
use super::matcher::{MIN_EVIDENCE, side};
use super::signature::row;

/// Side of the tiles searched for unmoved content.
const TILE: usize = 16;
/// Pixels of a tile that must differ from where the page says they came from.
const TILE_MOVED: usize = 8;
/// Side of the tiles searched for placeholders; two by two make the smallest one.
const FLAT_TILE: usize = 32;
/// Changed pixels above which something has left the view rather than blinked.
const VANISHED_PIXELS: usize = 400;

/// Whether the rows nearly repeat at another shift: half of the informative ones reappear, so
/// a few changed rows cannot settle an offset.
pub(super) fn repeats(rows: &[u64]) -> bool {
    (16..rows.len()).any(|shift| {
        let (mut informative, mut matching) = (0, 0);
        for y in 1..rows.len() - shift {
            if rows[y] != rows[y - 1] {
                informative += 1;
                matching += usize::from(rows[y] == rows[y + shift]);
            }
        }
        matching >= MIN_EVIDENCE && matching * 2 >= informative
    })
}

fn pixel(picture: &Picture, x: usize, y: usize) -> &[u8] {
    &row(picture, y)[x * BYTES_PER_PIXEL..(x + 1) * BYTES_PER_PIXEL]
}

/// Whether nearly all pixels that changed in these rows were one colour before: a placeholder
/// that has loaded.
pub(super) fn was_flat(
    old: &Picture,
    new: &Picture,
    rows: &Range<usize>,
    dy: isize,
    columns: &[bool],
) -> Option<[u8; BYTES_PER_PIXEL]> {
    let mut counts = HashMap::new();
    let mut total = 0;
    for y in rows.clone() {
        let (a, _) = row(new, y).as_chunks::<BYTES_PER_PIXEL>();
        let (b, _) = row(old, y.wrapping_add_signed(dy)).as_chunks::<BYTES_PER_PIXEL>();
        let changed = a
            .iter()
            .zip(b)
            .zip(columns)
            .filter(|((now, before), used)| **used && now != before);
        for ((_, before), _) in changed {
            *counts.entry(*before).or_insert(0usize) += 1;
            total += 1;
        }
    }
    counts
        .into_iter()
        .find(|&(_, n)| n * 20 >= total * 19)
        .map(|(colour, _)| colour)
}

/// Whether these rows lost much content to one colour, more than a caret or a spinner holds.
pub(super) fn vanished(
    old: &Picture,
    new: &Picture,
    rows: &Range<usize>,
    columns: &[bool],
) -> bool {
    was_flat(new, old, rows, 0, columns).is_some() && {
        let differing = rows.clone().map(|y| {
            let (a, _) = row(old, y).as_chunks::<BYTES_PER_PIXEL>();
            let (b, _) = row(new, y).as_chunks::<BYTES_PER_PIXEL>();
            a.iter()
                .zip(b)
                .zip(columns)
                .filter(|((p, q), used)| **used && p != q)
                .count()
        });
        differing.sum::<usize>() > VANISHED_PIXELS
    }
}

/// The most frequent colour of a frame, from every eighth pixel: the page behind the content.
pub(super) fn background(frame: &Picture) -> Option<[u8; BYTES_PER_PIXEL]> {
    let mut counts = HashMap::new();
    let (pixels, _) = frame.bgra().as_chunks::<BYTES_PER_PIXEL>();
    for pixel in pixels.iter().step_by(8) {
        *counts.entry(*pixel).or_insert(0usize) += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(c, n)| (n, c))
        .map(|(c, _)| c)
}

/// Whether the tile stayed in place although the page around it moved by `dy`. Where the old
/// frame does not reach that far, the other direction tells scrolled content from repeating one.
fn stayed(old: &Picture, new: &Picture, left: usize, top: usize, dy: isize) -> bool {
    let bytes = left * BYTES_PER_PIXEL..(left + TILE) * BYTES_PER_PIXEL;
    let unchanged =
        (top..top + TILE).all(|y| row(old, y)[bytes.clone()] == row(new, y)[bytes.clone()]);
    if !unchanged {
        return false;
    }
    // Borders and column lines look the same wherever the page is: the tile must change downwards.
    if (top + 1..top + TILE).all(|y| row(new, y)[bytes.clone()] == row(new, top)[bytes.clone()]) {
        return false;
    }
    let mut moved = 0;
    for y in top..top + TILE {
        for x in left..left + TILE {
            let here = pixel(new, x, y);
            let there = y
                .checked_add_signed(dy)
                .filter(|&at| at < old.height() as usize)
                .or_else(|| y.checked_add_signed(-dy));
            moved += usize::from(there.is_some_and(|at| here != pixel(old, x, at)));
        }
    }
    moved >= TILE_MOVED
}

/// Rows of the new frame with content that did not scroll: it is where it was in the old frame
/// and not where the offset would have brought it. A moved header at the top is not one. A side
/// bar is not either: it does so over most of the height.
pub(super) fn floating(
    old: &Picture,
    new: &Picture,
    margin: usize,
    rows: Range<usize>,
    dy: isize,
) -> Vec<Range<usize>> {
    let mut found = vec![false; new.height() as usize];
    if dy != 0 {
        let width = new.width() as usize;
        let side = side(margin, width);
        let step = TILE / 2;
        for left in (side..width.saturating_sub(side + TILE - 1)).step_by(step) {
            let tops: Vec<usize> = (rows.start..(rows.end + 1).saturating_sub(TILE))
                .step_by(step)
                .filter(|&top| stayed(old, new, left, top, dy))
                .collect();
            if tops.len() * step * 2 > rows.len() {
                continue;
            }
            for top in tops {
                // The edges of such a thing share their tiles with the page: take a tile more.
                let end = (top + 2 * TILE).min(found.len());
                found[top.saturating_sub(TILE)..end].fill(true);
            }
        }
    }
    let mut start = 0;
    let mut out = Vec::new();
    for run in found.chunk_by(|a, b| a == b) {
        if run[0] {
            out.push(start..start + run.len());
        }
        start += run.len();
    }
    out
}

/// The single colour of a tile of the picture, if it has one.
fn flat_colour(canvas: &Canvas, left: usize, top: usize) -> Option<[u8; BYTES_PER_PIXEL]> {
    let bytes = left * BYTES_PER_PIXEL..(left + FLAT_TILE) * BYTES_PER_PIXEL;
    let mut colour = [0; BYTES_PER_PIXEL];
    colour.copy_from_slice(&canvas.row(top)[bytes.start..bytes.start + BYTES_PER_PIXEL]);
    (top..top + FLAT_TILE)
        .all(|y| {
            let (pixels, _) = canvas.row(y)[bytes.clone()].as_chunks::<BYTES_PER_PIXEL>();
            pixels.iter().all(|p| *p == colour)
        })
        .then_some(colour)
}

/// Whether a block of 64 by 64 px of one colour, other than the background, is in the picture.
pub(super) fn has_placeholder(canvas: &Canvas, width: usize) -> bool {
    let across = width / FLAT_TILE;
    let down = canvas.rows() / FLAT_TILE;
    let tiles: Vec<_> = (0..down)
        .flat_map(|ty| (0..across).map(move |tx| (tx, ty)))
        .map(|(tx, ty)| flat_colour(canvas, tx * FLAT_TILE, ty * FLAT_TILE))
        .collect();
    let mut counts = HashMap::new();
    for colour in tiles.iter().flatten() {
        *counts.entry(*colour).or_insert(0usize) += 1;
    }
    let background = counts
        .into_iter()
        .max_by_key(|&(c, n)| (n, c))
        .map(|(c, _)| c);
    let at = |tx: usize, ty: usize| tiles[ty * across + tx].filter(|&c| Some(c) != background);
    (1..down).any(|ty| {
        (1..across).any(|tx| {
            at(tx, ty).is_some_and(|c| {
                [at(tx - 1, ty), at(tx, ty - 1), at(tx - 1, ty - 1)] == [Some(c); 3]
            })
        })
    })
}
