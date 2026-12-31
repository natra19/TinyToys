//! The magnifier: which pixels it shows, how large, and where it goes.

use std::fmt;

use crate::module::Rgb;

/// Cells per side delivered by the overlay.
pub const SIDE: usize = 15;
/// Cells per side shown, from closest to widest.
pub const ZOOM_STEPS: [usize; 5] = [5, 7, 9, 11, 15];
pub const DEFAULT_ZOOM: usize = 9;

/// The cells per side after `steps` of the wheel. Positive is closer, which means fewer cells.
pub fn zoom(current: usize, steps: i32) -> usize {
    let last = ZOOM_STEPS.len() - 1;
    let index = ZOOM_STEPS
        .iter()
        .position(|&cells| cells >= current)
        .unwrap_or(last);
    let distance = steps.unsigned_abs() as usize;
    let index = if steps > 0 {
        index.saturating_sub(distance)
    } else {
        index.saturating_add(distance).min(last)
    };
    ZOOM_STEPS[index]
}

/// The [`SIDE`] x [`SIDE`] screen pixels around the cursor, row by row; `None` is off screen.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pixels {
    cells: [Option<Rgb>; SIDE * SIDE],
}

impl Pixels {
    pub fn new(cells: [Option<Rgb>; SIDE * SIDE]) -> Self {
        Self { cells }
    }

    /// `None` when off screen or outside the grid.
    pub fn at(&self, column: usize, row: usize) -> Option<Rgb> {
        if column >= SIDE || row >= SIDE {
            return None;
        }
        self.cells[row * SIDE + column]
    }

    /// The pixel under the cursor.
    pub fn center(&self) -> Option<Rgb> {
        self.at(SIDE / 2, SIDE / 2)
    }
}

/// Screen contents must not reach a log, not even through `{:?}`.
impl fmt::Debug for Pixels {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Pixels")
    }
}

/// How the enlarged picture is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The colour of cells that are off screen.
    pub off_screen: Rgb,
    /// The outline of the centre cell.
    pub ring: Rgb,
    /// One pixel around the ring, so that it shows on any colour.
    pub ring_edge: Rgb,
    /// Thickness of the ring in pixels of the picture.
    pub ring_width: usize,
}

/// An RGB8 picture of `side_px` x `side_px` pixels showing the central `cells` x `cells`
/// pixels, nearest neighbour. `cells` is kept within 1 to [`SIDE`]; an even count shows the
/// cursor's pixel right of and below the middle.
pub fn enlarge(pixels: &Pixels, cells: usize, side_px: usize, look: &Look) -> Vec<u8> {
    let cells = cells.clamp(1, SIDE);
    let mut picture = vec![0; side_px * side_px * 3];
    let edge = |index: usize| index * side_px / cells;
    let first = SIDE / 2 - cells / 2;
    for row in 0..cells {
        for column in 0..cells {
            let color = pixels
                .at(first + column, first + row)
                .unwrap_or(look.off_screen);
            let area = Area {
                left: edge(column),
                top: edge(row),
                right: edge(column + 1),
                bottom: edge(row + 1),
            };
            area.fill(&mut picture, side_px, color);
        }
    }
    let middle = cells / 2;
    let centre = Area {
        left: edge(middle),
        top: edge(middle),
        right: edge(middle + 1),
        bottom: edge(middle + 1),
    };
    if look.ring_width > 0 {
        let ring = centre.grown(look.ring_width, side_px);
        ring.grown(1, side_px)
            .frame(&ring, &mut picture, side_px, look.ring_edge);
        ring.frame(&centre, &mut picture, side_px, look.ring);
    }
    picture
}

/// A rectangle of the picture; `right` and `bottom` are exclusive.
#[derive(Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

impl Area {
    fn grown(self, by: usize, limit: usize) -> Self {
        Self {
            left: self.left.saturating_sub(by),
            top: self.top.saturating_sub(by),
            right: self.right.saturating_add(by).min(limit),
            bottom: self.bottom.saturating_add(by).min(limit),
        }
    }

    fn fill(self, picture: &mut [u8], side_px: usize, color: Rgb) {
        for y in self.top..self.bottom {
            let row = &mut picture[(y * side_px + self.left) * 3..(y * side_px + self.right) * 3];
            for pixel in row.as_chunks_mut::<3>().0 {
                *pixel = [color.0, color.1, color.2];
            }
        }
    }

    /// Paints what lies between `self` and `inner`, which is inside it.
    fn frame(self, inner: &Self, picture: &mut [u8], side_px: usize, color: Rgb) {
        let above = Self {
            bottom: inner.top,
            ..self
        };
        let below = Self {
            top: inner.bottom,
            ..self
        };
        let before = Self {
            top: inner.top,
            bottom: inner.bottom,
            right: inner.left,
            ..self
        };
        let after = Self {
            top: inner.top,
            bottom: inner.bottom,
            left: inner.right,
            ..self
        };
        for area in [above, below, before, after] {
            area.fill(picture, side_px, color);
        }
    }
}

/// The top left corner of a box of `size` next to the cursor, inside `bounds`
/// (x, y, width, height). Right and below, flipped per axis at an edge, then kept inside.
/// The box never covers the cursor: if it cannot do both, it leaves the bounds.
pub fn place(
    cursor: (i32, i32),
    size: (i32, i32),
    gap: i32,
    bounds: (i32, i32, i32, i32),
) -> (i32, i32) {
    // at least one pixel away, or the box would start on the cursor's own pixel
    let gap = gap.max(1);
    let (x, y, width, height) = bounds;
    let across = Axis::new(cursor.0, size.0, gap, x, width);
    let down = Axis::new(cursor.1, size.1, gap, y, height);
    let left = across.position();
    let mut top = down.position();
    if across.covers(left) && down.covers(top) {
        top = down.clear_of_cursor();
    }
    (left, top)
}

/// One direction of [`place`].
struct Axis {
    cursor: i32,
    length: i32,
    start: i32,
    end: i32,
    after: i32,
    before: i32,
}

impl Axis {
    fn new(cursor: i32, length: i32, gap: i32, start: i32, extent: i32) -> Self {
        Self {
            cursor,
            length,
            start,
            end: start.saturating_add(extent),
            after: cursor.saturating_add(gap),
            before: cursor.saturating_sub(gap).saturating_sub(length),
        }
    }

    fn position(&self) -> i32 {
        let last = self.end.saturating_sub(self.length).max(self.start);
        if self.after >= self.start && self.after <= last {
            self.after
        } else if self.before >= self.start && self.before <= last {
            self.before
        } else {
            self.after.clamp(self.start, last)
        }
    }

    fn covers(&self, position: i32) -> bool {
        position <= self.cursor && self.cursor < position.saturating_add(self.length)
    }

    /// The side of the cursor with more room.
    fn clear_of_cursor(&self) -> i32 {
        if self.end.saturating_sub(self.cursor) >= self.cursor.saturating_sub(self.start) {
            self.after
        } else {
            self.before
        }
    }
}

#[cfg(test)]
mod tests;
