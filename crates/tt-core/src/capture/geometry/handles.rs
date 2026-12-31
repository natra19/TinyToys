//! The eight handles of a rectangle, and resizing by them or by keys.

use super::{Point, Rect};

/// A selection with a side shorter than this (at 100 %) shows only its corner handles.
pub const CORNERS_ONLY_BELOW: u32 = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Handle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

/// Which edge of one axis a handle drags.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Edge {
    Low,
    Neither,
    High,
}

impl Handle {
    /// Corners first, so that they win where handles overlap.
    pub const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomRight,
        Self::BottomLeft,
        Self::Top,
        Self::Right,
        Self::Bottom,
        Self::Left,
    ];

    fn edges(self) -> (Edge, Edge) {
        use Edge::{High, Low, Neither};
        match self {
            Self::TopLeft => (Low, Low),
            Self::Top => (Neither, Low),
            Self::TopRight => (High, Low),
            Self::Right => (High, Neither),
            Self::BottomRight => (High, High),
            Self::Bottom => (Neither, High),
            Self::BottomLeft => (Low, High),
            Self::Left => (Low, Neither),
        }
    }

    pub fn is_corner(self) -> bool {
        let (x, y) = self.edges();
        x != Edge::Neither && y != Edge::Neither
    }
}

/// One axis of a resize: `fixed` stays, the other edge goes to `moving`. Crossing over flips the
/// rectangle. At least `min` long (or all of `bounds`), inside `bounds`.
fn span(fixed: i64, moving: i64, min: u32, bounds: (i64, i64)) -> (i64, i64) {
    let (mut low, mut high) = (fixed.min(moving), fixed.max(moving));
    let min = i64::from(min).min(bounds.1 - bounds.0);
    if high - low < min {
        if moving >= fixed {
            high = low + min;
        } else {
            low = high - min;
        }
    }
    let shift = (bounds.0 - low).max(0) - (high - bounds.1).max(0);
    (low + shift, high + shift)
}

impl Rect {
    /// Where `handle` sits: on the edge pixels of the rectangle.
    pub fn handle_point(&self, handle: Handle) -> Point {
        let at = |edge: Edge, low: i64, high: i64| match edge {
            Edge::Low => low,
            Edge::Neither => low + (high - low) / 2,
            Edge::High => (high - 1).max(low),
        };
        let (x, y) = handle.edges();
        Point {
            x: super::coordinate(at(x, self.left(), self.right())),
            y: super::coordinate(at(y, self.top(), self.bottom())),
        }
    }

    /// The handle within `reach` pixels of `p`. Below [`CORNERS_ONLY_BELOW`], scaled by the
    /// caller, only corners count.
    pub fn handle_at(&self, p: Point, reach: u32, corners_only_below: u32) -> Option<Handle> {
        let small = self.width.min(self.height) < corners_only_below;
        Handle::ALL.into_iter().find(|&handle| {
            let at = self.handle_point(handle);
            (handle.is_corner() || !small)
                && at.x.abs_diff(p.x) <= reach
                && at.y.abs_diff(p.y) <= reach
        })
    }

    /// The rectangle after `handle` was dragged to the pixel `to`.
    pub fn resized(&self, handle: Handle, to: Point, bounds: Rect, min: u32) -> Rect {
        let to = bounds.nearest(to);
        let axis = |edge: Edge, low: i64, high: i64, to: i64, bounds: (i64, i64)| match edge {
            Edge::Neither => (low, high),
            // The pointer's pixel is inside the result.
            Edge::Low if to < high => span(high, to, min, bounds),
            Edge::Low => span(high, to + 1, min, bounds),
            Edge::High if to >= low => span(low, to + 1, min, bounds),
            Edge::High => span(low, to, min, bounds),
        };
        let (x, y) = handle.edges();
        let across = (bounds.left(), bounds.right());
        let down = (bounds.top(), bounds.bottom());
        let (left, right) = axis(x, self.left(), self.right(), to.x.into(), across);
        let (top, bottom) = axis(y, self.top(), self.bottom(), to.y.into(), down);
        Rect::from_edges(left, top, right, bottom)
    }

    /// `Ctrl`+arrows: the bottom right edge moves by `(dx, dy)`, never below `min` and never out
    /// of `bounds`.
    pub fn grown(&self, dx: i32, dy: i32, bounds: Rect, min: u32) -> Rect {
        let axis = |low: i64, high: i64, by: i32, limit: i64| {
            let least = (low + i64::from(min)).min(limit);
            (high + i64::from(by)).clamp(least, limit)
        };
        Rect::from_edges(
            self.left(),
            self.top(),
            axis(self.left(), self.right(), dx, bounds.right()),
            axis(self.top(), self.bottom(), dy, bounds.bottom()),
        )
    }
}
