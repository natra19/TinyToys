//! Pure layout, navigation, filtering, and placement for the Screen and Window pickers.
//!
//! Displays are numbered left-to-right, then top-to-bottom by their desktop position, because
//! Windows exposes no documented public API that reliably returns the Display Settings
//! "Identify" numbers. Window titles never enter any `Debug` output or log.

use tt_core::capture::geometry::scale_px;
use tt_core::capture::{Point, Rect};

use crate::flow::{Monitor, WindowInfo};

#[cfg(test)]
mod tests;

/// Logical padding inside the mini-map and gap between adjacent monitor tiles.
const MAP_PAD: f32 = 8.0;
const TILE_GAP: f32 = 4.0;
/// Logical margin from the monitor work area's edges for picker panels.
const PANEL_MARGIN: u32 = 16;

/// Target highlighted or chosen in Screen mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ScreenPick {
    /// Index into `ScreenMap::tiles` (0-based; display number is `index + 1`).
    Monitor(usize),
    /// All monitors joined in Windows' desktop arrangement.
    All,
}

/// One monitor laid out inside the mini-map (logical px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScreenTile {
    /// 1-based display number (left-to-right, then top-to-bottom).
    pub number: usize,
    /// Original index in the caller's `monitors` slice.
    pub monitor: Monitor,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl ScreenTile {
    pub(crate) fn bounds(&self) -> Rect {
        self.monitor.bounds
    }

    pub(crate) fn size_text(&self) -> String {
        format!(
            "{} \u{d7} {}",
            self.monitor.bounds.width, self.monitor.bounds.height
        )
    }

    fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// All monitors laid out in their exact relative Windows arrangement (including negative
/// coordinates).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScreenMap {
    pub tiles: Vec<ScreenTile>,
    /// Combined virtual desktop bounding rectangle (physical px).
    pub desktop: Rect,
    pub map_width: f32,
    pub map_height: f32,
}

impl ScreenMap {
    /// Builds a mini-map fitting inside `max_width x max_height` logical px.
    pub(crate) fn layout(monitors: &[Monitor], max_width: f32, max_height: f32) -> Self {
        let mut ordered: Vec<Monitor> = monitors.to_vec();
        ordered.sort_by_key(|m| (m.bounds.origin.x, m.bounds.origin.y));
        let desktop = ordered
            .iter()
            .fold(Rect::default(), |all, m| all.union(m.bounds));
        if ordered.is_empty() || desktop.is_empty() {
            return Self {
                tiles: Vec::new(),
                desktop,
                map_width: max_width,
                map_height: max_height,
            };
        }
        let inner_w = (max_width - 2.0 * MAP_PAD).max(40.0);
        let inner_h = (max_height - 2.0 * MAP_PAD).max(40.0);
        let scale = (inner_w / desktop.width as f32).min(inner_h / desktop.height as f32);
        let used_w = desktop.width as f32 * scale;
        let used_h = desktop.height as f32 * scale;
        let map_height = (used_h + 2.0 * MAP_PAD).clamp(112.0, max_height);
        let offset_x = (max_width - used_w) / 2.0;
        let offset_y = (map_height - used_h) / 2.0;
        let inset = TILE_GAP / 2.0;
        let tiles = ordered
            .into_iter()
            .enumerate()
            .map(|(i, monitor)| {
                let raw_x = offset_x + (monitor.bounds.origin.x - desktop.origin.x) as f32 * scale;
                let raw_y = offset_y + (monitor.bounds.origin.y - desktop.origin.y) as f32 * scale;
                let raw_w = monitor.bounds.width as f32 * scale;
                let raw_h = monitor.bounds.height as f32 * scale;
                let width = (raw_w - TILE_GAP).max(56.0);
                let height = (raw_h - TILE_GAP).max(36.0);
                ScreenTile {
                    number: i + 1,
                    monitor,
                    x: raw_x + inset,
                    y: raw_y + inset,
                    width,
                    height,
                }
            })
            .collect();
        Self {
            tiles,
            desktop,
            map_width: max_width,
            map_height,
        }
    }

    pub(crate) fn index_at(&self, point: Point) -> Option<usize> {
        self.tiles.iter().position(|t| t.bounds().contains(point))
    }

    pub(crate) fn all_size_text(&self) -> String {
        format!("{} \u{d7} {}", self.desktop.width, self.desktop.height)
    }

    /// Bounding rectangle of the tiles at `indices` in Windows' arrangement.
    pub(crate) fn bounds_of(&self, indices: &[usize]) -> Option<Rect> {
        let joined = indices
            .iter()
            .filter_map(|&i| self.tiles.get(i))
            .fold(Rect::default(), |all, tile| all.union(tile.bounds()));
        (!joined.is_empty()).then_some(joined)
    }

    /// Monitors that intersect `area` but are NOT listed in `allowed`.
    pub(crate) fn hidden_in(&self, area: Rect, allowed: &[Rect]) -> Vec<Rect> {
        self.tiles
            .iter()
            .map(ScreenTile::bounds)
            .filter(|bounds| !allowed.contains(bounds) && bounds.intersect(area).is_some())
            .collect()
    }

    /// Spatial arrow navigation across the arranged monitors and `All screens` (to the right).
    pub(crate) fn step(&self, current: ScreenPick, dx: i32, dy: i32) -> ScreenPick {
        if self.tiles.is_empty() {
            return ScreenPick::All;
        }
        match current {
            ScreenPick::All => {
                if dx < 0 {
                    // Move from `All screens` to the rightmost monitor.
                    let rightmost = self
                        .tiles
                        .iter()
                        .enumerate()
                        .max_by(|(_, a), (_, b)| {
                            a.center()
                                .0
                                .partial_cmp(&b.center().0)
                                .unwrap_or(std::cmp::Ordering::Equal)
                        })
                        .map_or(0, |(idx, _)| idx);
                    ScreenPick::Monitor(rightmost)
                } else {
                    ScreenPick::All
                }
            }
            ScreenPick::Monitor(index) => {
                let Some(here) = self.tiles.get(index) else {
                    return ScreenPick::Monitor(0);
                };
                let (cx, cy) = here.center();
                let mut best: Option<(usize, f32)> = None;
                for (i, tile) in self.tiles.iter().enumerate() {
                    if i == index {
                        continue;
                    }
                    let (tx, ty) = tile.center();
                    let (primary, cross) = if dx > 0 {
                        if tx <= cx + 1.0 {
                            continue;
                        }
                        (tx - cx, (ty - cy).abs())
                    } else if dx < 0 {
                        if tx >= cx - 1.0 {
                            continue;
                        }
                        (cx - tx, (ty - cy).abs())
                    } else if dy > 0 {
                        if ty <= cy + 1.0 {
                            continue;
                        }
                        (ty - cy, (tx - cx).abs())
                    } else if dy < 0 {
                        if ty >= cy - 1.0 {
                            continue;
                        }
                        (cy - ty, (tx - cx).abs())
                    } else {
                        continue;
                    };
                    let score = primary + cross * 2.5;
                    if best.is_none_or(|(_, s)| score < s) {
                        best = Some((i, score));
                    }
                }
                match best {
                    Some((next, _)) => ScreenPick::Monitor(next),
                    None if dx > 0 => ScreenPick::All,
                    None => ScreenPick::Monitor(index),
                }
            }
        }
    }
}

/// One row of the Window picker list. Intentionally has no `Debug`: titles must not be logged.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct WindowEntry {
    pub id: isize,
    pub pid: u32,
    pub title: String,
    pub subtitle: String,
    pub bounds: Rect,
    pub minimized: bool,
    pub blocked: bool,
}

/// Filters and orders windows for the Window picker: capturable windows first in z-order,
/// minimised windows last, matching `query` case-insensitively on title.
pub(crate) fn filter_windows(
    windows: &[WindowInfo],
    gone: &[isize],
    query: &str,
) -> Vec<WindowEntry> {
    let needle = query.trim().to_lowercase();
    let mut visible = Vec::new();
    let mut minimized = Vec::new();
    for w in windows {
        if w.unlisted || gone.contains(&w.id) {
            continue;
        }
        let title = w.title.clone();
        if !needle.is_empty() && !title.to_lowercase().contains(&needle) {
            continue;
        }
        let subtitle = if w.minimized {
            "Minimised".to_owned()
        } else {
            format!("{} \u{d7} {}", w.bounds.width, w.bounds.height)
        };
        let entry = WindowEntry {
            id: w.id,
            pid: w.pid,
            title,
            subtitle,
            bounds: w.bounds,
            minimized: w.minimized,
            blocked: w.blocked,
        };
        if w.minimized {
            minimized.push(entry);
        } else {
            visible.push(entry);
        }
    }
    visible.extend(minimized);
    visible
}

/// Moves the selected index in the Window picker list by `delta`, skipping nothing when moving
/// among capturable entries and stopping before minimised ones if any capturable row exists.
pub(crate) fn step_window(
    entries: &[WindowEntry],
    current: Option<usize>,
    delta: i32,
) -> Option<usize> {
    if entries.is_empty() {
        return None;
    }
    let last = entries.len() - 1;
    let next = match current {
        Some(i) if delta > 0 => (i + 1).min(last),
        Some(i) if delta < 0 => i.saturating_sub(1),
        Some(i) => i.min(last),
        None if delta >= 0 => 0,
        None => last,
    };
    Some(next)
}

/// Places a picker panel horizontally centred near the lower edge of `monitor.work`, clamped
/// inside `monitor.work` so it never hides the top mode strip or runs off a scaled monitor.
pub(crate) fn panel_place(monitor: Monitor, size: (u32, u32)) -> Rect {
    let margin = i64::from(scale_px(PANEL_MARGIN, monitor.percent()));
    let work = monitor.work;
    let w = i64::from(size.0);
    let h = i64::from(size.1);
    let min_x = work.left() + margin;
    let max_x = work.right() - margin - w;
    let x = if max_x >= min_x {
        (work.left() + (i64::from(work.width) - w) / 2).clamp(min_x, max_x)
    } else {
        (work.right() - w).max(work.left())
    };
    let min_y = work.top() + margin;
    let max_y = work.bottom() - margin - h;
    let y = if max_y >= min_y {
        max_y
    } else {
        (work.bottom() - h).max(work.top())
    };
    Rect {
        origin: Point {
            x: x as i32,
            y: y as i32,
        },
        width: size.0,
        height: size.1,
    }
}
