//! A desktop made of monitors of different sizes and DPI.

use super::{Point, Rect};

/// A length given at 100 % in the pixels of a monitor at `percent` (150 for 144 DPI), at least 1.
pub fn scale_px(length: u32, percent: u32) -> u32 {
    let scaled = (u64::from(length) * u64::from(percent) + 50) / 100;
    u32::try_from(scaled).unwrap_or(u32::MAX).max(1)
}

/// The rectangle around all monitors.
pub fn monitors_bounds(monitors: &[Rect]) -> Option<Rect> {
    let all = monitors
        .iter()
        .fold(Rect::default(), |all, &m| all.union(m));
    (!all.is_empty()).then_some(all)
}

/// The parts of `selection` on each monitor, as (index, part) in virtual desktop pixels. Pixels
/// are joined as they are, never scaled; what no part covers is on no monitor.
pub fn monitor_pieces(selection: Rect, monitors: &[Rect]) -> Vec<(usize, Rect)> {
    monitors
        .iter()
        .enumerate()
        .filter_map(|(i, &m)| Some((i, selection.intersect(m)?)))
        .collect()
}

/// The monitor holding `p`, else the nearest one.
pub fn monitor_at(p: Point, monitors: &[Rect]) -> Option<usize> {
    let away = |m: &Rect| {
        let near = m.nearest(p);
        let dx = u128::from(near.x.abs_diff(p.x));
        let dy = u128::from(near.y.abs_diff(p.y));
        dx * dx + dy * dy
    };
    monitors
        .iter()
        .enumerate()
        .filter(|(_, m)| !m.is_empty())
        .min_by_key(|(_, m)| away(m))
        .map(|(i, _)| i)
}
