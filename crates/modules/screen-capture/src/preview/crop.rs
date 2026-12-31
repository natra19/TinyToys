//! The crop frame of the preview: handles, moving and the keys. Arithmetic only, in picture
//! pixels.

use tt_core::capture::{Point, Rect};

/// Smallest side a frame can be pulled to.
const LEAST: i64 = 8;

#[derive(Clone, Copy, Debug)]
struct Grab {
    /// Which edge follows across and down: -1 the near one, 1 the far one, 0 neither.
    edges: (i8, i8),
    from: Point,
    start: Rect,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CropFrame {
    rect: Rect,
    /// The picture the frame stays inside.
    bounds: Rect,
    grab: Option<Grab>,
}

/// Both edges of one direction after a pull.
fn pulled(edge: i8, (low, high): (i64, i64), by: i64, (min, max): (i64, i64)) -> (i64, i64) {
    let least = LEAST.min(max - min);
    match edge {
        -1 => ((low + by).clamp(min, (high - least).max(min)), high),
        1 => (low, (high + by).clamp((low + least).min(max), max)),
        _ => (low, high),
    }
}

impl CropFrame {
    pub(crate) fn new(bounds: Rect) -> Self {
        Self {
            rect: bounds,
            bounds,
            grab: None,
        }
    }

    pub(crate) fn rect(&self) -> Rect {
        self.rect
    }

    /// Gives up a drag under way: the frame goes back. `false` without one.
    pub(crate) fn cancel(&mut self) -> bool {
        let grab = self.grab.take();
        if let Some(grab) = grab {
            self.rect = grab.start;
        }
        grab.is_some()
    }

    /// The corners and the middles of the sides.
    pub(crate) fn handles(&self) -> [Point; 8] {
        let r = self.rect;
        let (left, top, right, bottom) = (r.left(), r.top(), r.right(), r.bottom());
        let (x, y) = ((left + right) / 2, (top + bottom) / 2);
        [
            (left, top),
            (x, top),
            (right, top),
            (right, y),
            (right, bottom),
            (x, bottom),
            (left, bottom),
            (left, y),
        ]
        .map(|(x, y)| Point {
            x: x as i32,
            y: y as i32,
        })
    }

    /// A press at `at`; `reach` is how near an edge counts. Inside the frame it moves it.
    pub(crate) fn pressed(&mut self, at: Point, reach: u32) {
        let near = |value: i32, edge: i64| (i64::from(value) - edge).unsigned_abs() <= reach.into();
        let r = self.rect;
        let within = |value: i32, low: i64, high: i64| {
            (low - i64::from(reach)..=high + i64::from(reach)).contains(&i64::from(value))
        };
        if !within(at.x, r.left(), r.right()) || !within(at.y, r.top(), r.bottom()) {
            return;
        }
        let side = |value: i32, low: i64, high: i64| {
            if near(value, high) {
                1
            } else if near(value, low) {
                -1
            } else {
                0
            }
        };
        self.grab = Some(Grab {
            edges: (
                side(at.x, r.left(), r.right()),
                side(at.y, r.top(), r.bottom()),
            ),
            from: at,
            start: r,
        });
    }

    pub(crate) fn moved(&mut self, at: Point) {
        let Some(Grab { edges, from, start }) = self.grab else {
            return;
        };
        let by = (
            i64::from(at.x) - i64::from(from.x),
            i64::from(at.y) - i64::from(from.y),
        );
        if edges == (0, 0) {
            self.rect = start
                .translated(by.0 as i32, by.1 as i32)
                .clamped_into(self.bounds);
            return;
        }
        let b = self.bounds;
        let (left, right) = pulled(
            edges.0,
            (start.left(), start.right()),
            by.0,
            (b.left(), b.right()),
        );
        let (top, bottom) = pulled(
            edges.1,
            (start.top(), start.bottom()),
            by.1,
            (b.top(), b.bottom()),
        );
        self.rect = Rect::from_edges(left, top, right, bottom);
    }

    pub(crate) fn released(&mut self) {
        self.grab = None;
    }

    /// An arrow key: moves the frame, or with `resize` its bottom right corner.
    pub(crate) fn nudge(&mut self, dx: i32, dy: i32, resize: bool) {
        if resize {
            let (r, b) = (self.rect, self.bounds);
            let (_, right) = pulled(1, (r.left(), r.right()), dx.into(), (b.left(), b.right()));
            let (_, bottom) = pulled(1, (r.top(), r.bottom()), dy.into(), (b.top(), b.bottom()));
            self.rect = Rect::from_edges(r.left(), r.top(), right, bottom);
        } else {
            self.rect = self.rect.translated(dx, dy).clamped_into(self.bounds);
        }
    }
}

#[cfg(test)]
mod tests;
