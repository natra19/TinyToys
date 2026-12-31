//! Where the frame, the bar and the countdown of a recording go, in physical desktop pixels.
//! Pure.

use tt_core::capture::Rect;
use tt_core::capture::geometry::scale_px;

use crate::flow::Monitor;
use crate::scroll::home;

/// Thickness of the frame at 100 % (3 px saturated red + 1 px inner white line).
const FRAME: u32 = 4;
/// Between the frame and the bar, and to the edges of the work area.
const GAP: u32 = 8;

/// One side of the recording frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Edge {
    pub rect: Rect,
    /// Drawn inside the recorded region because outside it would leave the monitor.
    pub inside: bool,
}

fn at(left: i64, top: i64, size: (u32, u32)) -> Rect {
    Rect::from_edges(left, top, left + i64::from(size.0), top + i64::from(size.1))
}

fn within(inner: Rect, outer: Rect) -> bool {
    inner.left() >= outer.left()
        && inner.top() >= outer.top()
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

fn clamp_axis(pos: i64, size: u32, start: i64, end: i64) -> i64 {
    pos.clamp(start, (end - i64::from(size)).max(start))
}

fn middle(region: Rect, size: (u32, u32)) -> i64 {
    region.left() + (i64::from(region.width) - i64::from(size.0)) / 2
}

/// The four edges of the frame (top, bottom, left, right).
///
/// An edge that would leave `monitor.bounds` is drawn inside `region` instead, each side on its
/// own. When Windows cannot exclude our windows from capture (`!can_exclude`), inside edges are
/// omitted (`None`) so they never appear in the recording.
pub(crate) fn edges(region: Rect, monitor: Monitor, can_exclude: bool) -> [Option<Edge>; 4] {
    let t = scale_px(FRAME, monitor.percent()).max(1);
    let t64 = i64::from(t);
    let bounds = monitor.bounds;
    let left_in = region.left() - t64 < bounds.left();
    let right_in = region.right() + t64 > bounds.right();
    let top_in = region.top() - t64 < bounds.top();
    let bottom_in = region.bottom() + t64 > bounds.bottom();

    let fl = if left_in {
        region.left()
    } else {
        region.left() - t64
    };
    let fr = if right_in {
        region.right()
    } else {
        region.right() + t64
    };
    let ft = if top_in {
        region.top()
    } else {
        region.top() - t64
    };
    let fb = if bottom_in {
        region.bottom()
    } else {
        region.bottom() + t64
    };

    let side_top = if top_in && !can_exclude {
        region.top()
    } else {
        ft + t64
    };
    let side_bottom = if bottom_in && !can_exclude {
        region.bottom()
    } else {
        fb - t64
    };

    let make = |rect: Rect, inside: bool| (!inside || can_exclude).then_some(Edge { rect, inside });
    [
        make(Rect::from_edges(fl, ft, fr, ft + t64), top_in),
        make(Rect::from_edges(fl, fb - t64, fr, fb), bottom_in),
        make(
            Rect::from_edges(fl, side_top, fl + t64, side_bottom),
            left_in,
        ),
        make(
            Rect::from_edges(fr - t64, side_top, fr, side_bottom),
            right_in,
        ),
    ]
}

/// The bar: below the region, else above. When neither fits on the recorded monitor:
/// - with `can_exclude`, it stays on the recorded monitor at its top centre (over the region);
/// - without `can_exclude` (before Windows 10 2004), it prefers the top of another monitor so
///   it stays out of the video, falling back to the top centre of the recorded monitor.
///
/// The boolean is `true` when the returned rectangle intersects `region`.
pub(crate) fn bar(
    region: Rect,
    monitors: &[Monitor],
    size: impl Fn(Monitor) -> (u32, u32),
    can_exclude: bool,
) -> Option<(Rect, bool)> {
    let own = home(region, monitors)?;
    let (w, h) = size(own);
    let gap = i64::from(scale_px(GAP + FRAME, own.percent()));
    let work = own.work;
    let along = clamp_axis(middle(region, (w, h)), w, work.left(), work.right());
    let beside = [
        at(along, region.bottom() + gap, (w, h)),
        at(along, region.top() - gap - i64::from(h), (w, h)),
    ];
    if let Some(place) = beside.into_iter().find(|&place| within(place, work)) {
        return Some((place, false));
    }
    let top = |monitor: Monitor| {
        let (w, h) = size(monitor);
        let margin = i64::from(scale_px(GAP, monitor.percent()));
        let work = monitor.work;
        let left = clamp_axis(middle(work, (w, h)), w, work.left(), work.right());
        at(left, work.top() + margin, (w, h))
    };
    if !can_exclude
        && let Some(free) = monitors
            .iter()
            .map(|&m| top(m))
            .find(|place| place.intersect(region).is_none())
    {
        return Some((free, false));
    }
    let place = top(own);
    Some((place, place.intersect(region).is_some()))
}

/// Keeps a dragged bar inside its monitor's work area.
pub(crate) fn clamp_bar(place: Rect, monitors: &[Monitor]) -> Rect {
    let Some(monitor) = home(place, monitors) else {
        return place;
    };
    let work = monitor.work;
    let x = clamp_axis(place.left(), place.width, work.left(), work.right());
    let y = clamp_axis(place.top(), place.height, work.top(), work.bottom());
    at(x, y, (place.width, place.height))
}

/// Over the middle of the region.
pub(crate) fn countdown(region: Rect, size: (u32, u32)) -> Rect {
    let top = region.top() + (i64::from(region.height) - i64::from(size.1)) / 2;
    at(middle(region, size), top, size)
}
