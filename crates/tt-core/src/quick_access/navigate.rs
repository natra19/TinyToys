//! Arrow keys on the board: the nearest item in a direction.

use super::Rect;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Index into the rectangles given.
    To(usize),
    /// Up from the top: the filter field.
    Filter,
    Stay,
}

/// Rectangles that share the other axis with `from` come first, then the smallest step ahead,
/// then the smallest sideways offset.
pub fn navigate(rects: &[Rect], from: usize, direction: Direction) -> Move {
    let Some(current) = rects.get(from) else {
        return Move::Stay;
    };
    let best = rects
        .iter()
        .enumerate()
        .filter_map(|(i, rect)| Some((score(current, rect, direction)?, i)))
        .min_by(|a, b| {
            let ((an, ap, ao), (bn, bp, bo)) = (a.0, b.0);
            an.cmp(&bn)
                .then(ap.total_cmp(&bp))
                .then(ao.total_cmp(&bo))
                .then(a.1.cmp(&b.1))
        });
    match best {
        Some((_, i)) => Move::To(i),
        None if direction == Direction::Up => Move::Filter,
        None => Move::Stay,
    }
}

/// `(does not overlap sideways, gap ahead, sideways offset)`, or `None` if not ahead.
fn score(from: &Rect, to: &Rect, direction: Direction) -> Option<(bool, f32, f32)> {
    // half a pixel of tolerance for rounding in the layout
    let gap = match direction {
        Direction::Left => from.x - to.right(),
        Direction::Right => to.x - from.right(),
        Direction::Up => from.y - to.bottom(),
        Direction::Down => to.y - from.bottom(),
    };
    if gap < -0.5 {
        return None;
    }
    let across = |r: &Rect| match direction {
        Direction::Left | Direction::Right => (r.y, r.bottom()),
        Direction::Up | Direction::Down => (r.x, r.right()),
    };
    let (a, b) = (across(from), across(to));
    let apart = a.1.min(b.1) - a.0.max(b.0) <= 0.5;
    let offset = ((a.0 + a.1) - (b.0 + b.1)).abs() / 2.0;
    Some((apart, gap, offset))
}
