//! One picture of the GIF: the rectangle that changed, its palette and indices.

use super::palette::{self, Rgb};

/// Part of the canvas to draw over the pictures before it.
#[derive(Debug)]
pub struct Frame {
    pub left: u32,
    pub top: u32,
    pub width: u32,
    pub height: u32,
    /// RGB triples.
    pub palette: Vec<u8>,
    /// The index that leaves the canvas as it is.
    pub transparent: Option<u8>,
    pub pixels: Vec<u8>,
}

/// The smallest rectangle outside which two RGB pictures `width` wide are equal: left, top,
/// width, height.
pub fn changed(before: &[u8], after: &[u8], width: u32) -> Option<(u32, u32, u32, u32)> {
    let row = width as usize * 3;
    let (mut left, mut right) = (row, 0);
    let (mut top, mut bottom) = (None, 0);
    for (y, (a, b)) in before.chunks(row).zip(after.chunks(row)).enumerate() {
        if a == b {
            continue;
        }
        top.get_or_insert(y);
        bottom = y;
        let differs = |(x, y): (&u8, &u8)| x != y;
        if let Some(first) = a.iter().zip(b).position(differs) {
            left = left.min(first);
        }
        if let Some(last) = a.iter().zip(b).rposition(differs) {
            right = right.max(last);
        }
    }
    let top = top?;
    let (left, right) = (left / 3, right / 3);
    Some((
        left as u32,
        top as u32,
        (right - left + 1) as u32,
        (bottom - top + 1) as u32,
    ))
}

/// What to draw so that a canvas showing `before` shows `after`. Both are RGB, `width` wide and
/// of one size. `None` when nothing changed. Without `before` the whole picture is drawn.
pub fn make(before: Option<&[u8]>, after: &[u8], width: u32) -> Option<Frame> {
    let height = (after.len() / (width.max(1) as usize * 3)) as u32;
    let (left, top, w, h) = match before {
        Some(before) => changed(before, after, width)?,
        None => (0, 0, width, height),
    };
    let start = |y: u32| ((y * width + left) * 3) as usize;
    let rows = move |of| {
        let of: &[u8] = of;
        (top..top + h).flat_map(move |y| {
            of[start(y)..start(y) + w as usize * 3]
                .as_chunks::<3>()
                .0
                .iter()
                .copied()
        })
    };
    // Pixels that stay get no colour of the palette.
    let kept: Vec<bool> = match before {
        Some(before) => rows(before).zip(rows(after)).map(|(a, b)| a == b).collect(),
        None => Vec::new(),
    };
    let new = rows(after)
        .enumerate()
        .filter(|&(i, _)| !kept.get(i).copied().unwrap_or(false))
        .map(|(_, pixel): (usize, Rgb)| pixel);
    let indexed = palette::index(new);
    let mut colours = indexed.colours;
    let mut transparent = None;
    let pixels = if kept.contains(&true) {
        let clear = colours.len() as u8;
        transparent = Some(clear);
        colours.push([0; 3]);
        let mut next = indexed.indices.into_iter();
        kept.iter()
            .map(|&kept| {
                if kept {
                    clear
                } else {
                    next.next().unwrap_or(clear)
                }
            })
            .collect()
    } else {
        indexed.indices
    };
    Some(Frame {
        left,
        top,
        width: w,
        height: h,
        palette: colours.concat(),
        transparent,
        pixels,
    })
}
