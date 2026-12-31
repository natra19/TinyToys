//! Places on the virtual desktop, always in physical pixels.

mod handles;
mod monitors;

pub use handles::{CORNERS_ONLY_BELOW, Handle};
pub use monitors::{monitor_at, monitor_pieces, monitors_bounds, scale_px};

/// A point in physical pixels of the virtual desktop. Left of or above the primary monitor the
/// coordinates are negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// A rectangle in physical pixels of the virtual desktop. It covers the pixels from `left` up to,
/// but not including, `right` (likewise from top to bottom).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    /// Top left corner.
    pub origin: Point,
    pub width: u32,
    pub height: u32,
}

fn coordinate(value: i64) -> i32 {
    value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn extent(value: i64) -> u32 {
    value.clamp(0, i64::from(u32::MAX)) as u32
}

impl Rect {
    /// The rectangle between two edge pairs; empty when `right <= left` or `bottom <= top`.
    pub fn from_edges(left: i64, top: i64, right: i64, bottom: i64) -> Self {
        Self {
            origin: Point {
                x: coordinate(left),
                y: coordinate(top),
            },
            width: extent(right - left),
            height: extent(bottom - top),
        }
    }

    /// The rectangle of a drag from pixel `a` to pixel `b`, in any direction. Both pixels are
    /// inside, so a drag can reach the last row and column of a monitor.
    pub fn spanning(a: Point, b: Point) -> Self {
        Self::from_edges(
            a.x.min(b.x).into(),
            a.y.min(b.y).into(),
            i64::from(a.x.max(b.x)) + 1,
            i64::from(a.y.max(b.y)) + 1,
        )
    }

    pub fn left(&self) -> i64 {
        self.origin.x.into()
    }

    pub fn top(&self) -> i64 {
        self.origin.y.into()
    }

    /// The first column past the rectangle.
    pub fn right(&self) -> i64 {
        self.left() + i64::from(self.width)
    }

    /// The first row past the rectangle.
    pub fn bottom(&self) -> i64 {
        self.top() + i64::from(self.height)
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn contains(&self, p: Point) -> bool {
        (self.left()..self.right()).contains(&p.x.into())
            && (self.top()..self.bottom()).contains(&p.y.into())
    }

    /// The pixels in both, or `None` when there are none.
    pub fn intersect(&self, other: Self) -> Option<Self> {
        let both = Self::from_edges(
            self.left().max(other.left()),
            self.top().max(other.top()),
            self.right().min(other.right()),
            self.bottom().min(other.bottom()),
        );
        (!both.is_empty()).then_some(both)
    }

    /// The smallest rectangle holding both. An empty one does not count.
    pub fn union(&self, other: Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => other,
            (_, true) => *self,
            _ => Self::from_edges(
                self.left().min(other.left()),
                self.top().min(other.top()),
                self.right().max(other.right()),
                self.bottom().max(other.bottom()),
            ),
        }
    }

    /// Grown by `by` pixels on every side.
    pub fn inflate(&self, by: u32) -> Self {
        let by = i64::from(by);
        Self::from_edges(
            self.left() - by,
            self.top() - by,
            self.right() + by,
            self.bottom() + by,
        )
    }

    pub fn translated(&self, dx: i32, dy: i32) -> Self {
        Self {
            origin: Point {
                x: self.origin.x.saturating_add(dx),
                y: self.origin.y.saturating_add(dy),
            },
            ..*self
        }
    }

    /// Moved, without changing its size, until it lies inside `bounds`. A side longer than that of
    /// `bounds` is cut to it. This is how a selection moves by drag or arrow keys:
    /// `selection.translated(dx, dy).clamped_into(bounds)`.
    pub fn clamped_into(&self, bounds: Self) -> Self {
        let width = self.width.min(bounds.width);
        let height = self.height.min(bounds.height);
        let left = self
            .left()
            .clamp(bounds.left(), bounds.right() - i64::from(width));
        let top = self
            .top()
            .clamp(bounds.top(), bounds.bottom() - i64::from(height));
        Self::from_edges(left, top, left + i64::from(width), top + i64::from(height))
    }

    /// The nearest pixel of `bounds` to `p`; `p` itself when `bounds` is empty.
    pub fn nearest(&self, p: Point) -> Point {
        if self.is_empty() {
            return p;
        }
        Point {
            x: coordinate(i64::from(p.x).clamp(self.left(), self.right() - 1)),
            y: coordinate(i64::from(p.y).clamp(self.top(), self.bottom() - 1)),
        }
    }
}

#[cfg(test)]
mod tests;
