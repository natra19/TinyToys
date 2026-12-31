//! Where the panel and the frame go, in physical desktop pixels. Pure.

use tt_core::capture::Rect;
use tt_core::capture::geometry::scale_px;

use crate::flow::Monitor;

/// Thickness of the frame at 100 %, and while the match is lost.
const FRAME: u32 = 3;
const FRAME_LOST: u32 = 5;
/// Between the frame and the panel or chip, and to the edges of the work area.
const GAP: u32 = 8;

fn at(left: i64, top: i64, size: (u32, u32)) -> Rect {
    Rect::from_edges(left, top, left + i64::from(size.0), top + i64::from(size.1))
}

fn within(inner: Rect, outer: Rect) -> bool {
    inner.left() >= outer.left()
        && inner.top() >= outer.top()
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

/// The monitor holding the middle of the region; the first one otherwise.
pub(crate) fn home(region: Rect, monitors: &[Monitor]) -> Option<Monitor> {
    let middle = tt_core::capture::Point {
        x: region.origin.x.saturating_add_unsigned(region.width / 2),
        y: region.origin.y.saturating_add_unsigned(region.height / 2),
    };
    monitors
        .iter()
        .find(|m| m.bounds.contains(middle))
        .or(monitors.first())
        .copied()
}

/// The panel: right of the region, else left, below, above, else on another monitor. `true`
/// with it when no place is free of the region; it then takes the bottom right corner.
/// `size` is the panel's size on a monitor.
pub(crate) fn panel(
    region: Rect,
    monitors: &[Monitor],
    size: impl Fn(Monitor) -> (u32, u32),
) -> Option<(Rect, bool)> {
    let home = home(region, monitors)?;
    let (w, h) = size(home);
    let gap = i64::from(scale_px(GAP + FRAME_LOST, home.percent()));
    let work = home.work;
    let level = region
        .top()
        .min(work.bottom() - i64::from(h))
        .max(work.top());
    let along = region
        .left()
        .min(work.right() - i64::from(w))
        .max(work.left());
    let beside = [
        at(region.right() + gap, level, (w, h)),
        at(region.left() - gap - i64::from(w), level, (w, h)),
        at(along, region.bottom() + gap, (w, h)),
        at(along, region.top() - gap - i64::from(h), (w, h)),
    ];
    if let Some(place) = beside.into_iter().find(|&place| within(place, work)) {
        return Some((place, false));
    }
    let corner = |monitor: Monitor| {
        let (w, h) = size(monitor);
        let margin = i64::from(scale_px(GAP, monitor.percent()));
        let work = monitor.work;
        at(
            work.right() - margin - i64::from(w),
            work.bottom() - margin - i64::from(h),
            (w, h),
        )
    };
    let free = monitors
        .iter()
        .map(|&m| corner(m))
        .find(|place| place.intersect(region).is_none());
    Some(free.map_or_else(|| (corner(home), true), |place| (place, false)))
}

fn thickness(monitor: Monitor, lost: bool) -> u32 {
    scale_px(if lost { FRAME_LOST } else { FRAME }, monitor.percent()).max(1)
}

/// The four edges of the frame, all outside the region: top, bottom, left, right.
pub(crate) fn edges(region: Rect, monitor: Monitor, lost: bool) -> [Rect; 4] {
    let t = thickness(monitor, lost);
    let (left, top) = (region.left(), region.top());
    let (right, bottom) = (region.right(), region.bottom());
    let wide = region.width + 2 * t;
    let t64 = i64::from(t);
    [
        at(left - t64, top - t64, (wide, t)),
        at(left - t64, bottom, (wide, t)),
        at(left - t64, top, (t, region.height)),
        at(right, top, (t, region.height)),
    ]
}

/// The size chip above the frame; `None` when there is no room above the region.
pub(crate) fn chip(region: Rect, monitor: Monitor, size: (u32, u32)) -> Option<Rect> {
    let t = i64::from(thickness(monitor, true));
    let place = at(
        region.left() - t,
        region.top() - t - i64::from(size.1),
        size,
    );
    (place.top() >= monitor.work.top()).then_some(place)
}
