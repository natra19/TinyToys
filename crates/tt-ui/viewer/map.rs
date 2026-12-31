//! The change map: where the changes are on a strip as high as the view. Pure arithmetic.

use std::ops::Range;

/// The least height of a mark, in px.
const LEAST: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Mark {
    pub(super) y: f32,
    pub(super) h: f32,
    pub(super) current: bool,
}

/// The marks of `spans`, the changes as ranges of visual rows in order, on a strip `height` px
/// high that stands for `total` rows. Marks that would touch the same pixel row are one, so
/// there are never more than the strip has pixel rows; the current change comes last, alone.
pub(super) fn marks(
    spans: &[Range<usize>],
    total: usize,
    height: f32,
    current: Option<usize>,
) -> Vec<Mark> {
    if total == 0 || height < LEAST {
        return Vec::new();
    }
    let place = |span: &Range<usize>| {
        let at = |row: usize| row as f32 / total as f32 * height;
        let y = at(span.start).floor().min(height - LEAST).max(0.0);
        (y, at(span.end).ceil().max(y + LEAST).min(height))
    };
    let mut merged: Vec<(f32, f32)> = Vec::new();
    for (index, span) in spans.iter().enumerate() {
        if Some(index) == current {
            continue;
        }
        let (y, end) = place(span);
        match merged.last_mut() {
            Some(last) if y < last.1 => last.1 = last.1.max(end),
            _ => merged.push((y, end)),
        }
    }
    let mark = |(y, end): (f32, f32), current| Mark {
        y,
        h: end - y,
        current,
    };
    let mut marks: Vec<Mark> = merged.into_iter().map(|m| mark(m, false)).collect();
    if let Some(span) = current.and_then(|at| spans.get(at)) {
        marks.push(mark(place(span), true));
    }
    marks
}

/// The change nearest to visual row `at`.
pub(super) fn nearest(spans: &[Range<usize>], at: usize) -> Option<usize> {
    let after = spans.partition_point(|span| span.end <= at);
    let distance = |index: &usize| {
        let span = &spans[*index];
        if at < span.start {
            span.start - at
        } else {
            (at + 1).saturating_sub(span.end)
        }
    };
    [after.checked_sub(1), Some(after)]
        .into_iter()
        .flatten()
        .filter(|&index| index < spans.len())
        .min_by_key(distance)
}

#[cfg(test)]
mod tests;
