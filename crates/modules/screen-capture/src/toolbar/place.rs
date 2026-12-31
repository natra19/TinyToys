//! Where the windows of the chrome go, in physical desktop pixels.

use tt_core::capture::Rect;
use tt_core::capture::geometry::scale_px;

use super::{Anchor, Strip};

/// Distance to the edges of the work area, at 100 %.
const MARGIN: u32 = 8;
/// Distance between the selection and its toolbar.
const GAP: u32 = 8;
/// The strip from the top of its monitor.
const STRIP_TOP: u32 = 14;

fn rect(left: i64, top: i64, size: (u32, u32)) -> Rect {
    Rect::from_edges(left, top, left + i64::from(size.0), top + i64::from(size.1))
}

/// The work area of the anchor's monitor less its margin.
fn room(anchor: &Anchor) -> Rect {
    let by = i64::from(scale_px(MARGIN, anchor.monitor.percent()));
    let work = anchor.monitor.work;
    Rect::from_edges(
        work.left() + by,
        work.top() + by,
        work.right() - by,
        work.bottom() - by,
    )
}

/// A bar of `size`: below the selection with their right edges aligned, else above, else
/// inside its bottom edge; always inside the work area.
pub(crate) fn beside(anchor: &Anchor, size: (u32, u32)) -> Rect {
    let gap = i64::from(scale_px(GAP, anchor.monitor.percent()));
    let room = room(anchor);
    let selection = anchor.rect;
    let height = i64::from(size.1);
    let below = selection.bottom() + gap;
    let above = selection.top() - gap - height;
    let top = if below + height <= room.bottom() {
        below
    } else if above >= room.top() {
        above
    } else {
        selection.bottom().min(room.bottom()) - gap - height
    };
    rect(selection.right() - i64::from(size.0), top, size).clamped_into(room)
}

/// In the middle of the anchor, inside the work area.
pub(crate) fn over(anchor: &Anchor, size: (u32, u32)) -> Rect {
    let selection = anchor.rect;
    let middle = |low: i64, high: i64, length: u32| (low + high - i64::from(length)) / 2;
    rect(
        middle(selection.left(), selection.right(), size.0),
        middle(selection.top(), selection.bottom(), size.1),
        size,
    )
    .clamped_into(room(anchor))
}

/// Top centre of the monitor under the pointer; at the bottom when the pointer to avoid comes
/// within it.
pub(crate) fn strip(strip: &Strip, size: (u32, u32)) -> Rect {
    let monitor = strip.monitor;
    let gap = i64::from(scale_px(STRIP_TOP, monitor.percent()));
    let bounds = monitor.bounds;
    let left = (bounds.left() + bounds.right() - i64::from(size.0)) / 2;
    let top = rect(left, bounds.top() + gap, size);
    let near = top.inflate(scale_px(GAP, monitor.percent()));
    if strip.avoid.is_some_and(|p| near.contains(p)) {
        let bottom = monitor.work.bottom() - gap - i64::from(size.1);
        rect(left, bottom, size).clamped_into(monitor.work)
    } else {
        top.clamped_into(monitor.work)
    }
}
