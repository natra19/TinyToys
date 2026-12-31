//! Where a note window goes: pure geometry over the monitors the caller found. Rectangles are
//! physical pixels of the virtual desktop; sizes named "logical" are at 96 dpi.

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// Default, minimum and title strip sizes, logical.
pub const DEFAULT_SIZE: (i32, i32) = (280, 240);
pub const MIN_SIZE: (i32, i32) = (180, 120);
pub const STRIP_HEIGHT: i32 = 32;

const BASE_DPI: u32 = 96;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    fn overlap(self, other: Rect) -> i64 {
        let width = self
            .right()
            .min(other.right())
            .saturating_sub(self.x.max(other.x));
        let height = self
            .bottom()
            .min(other.bottom())
            .saturating_sub(self.y.max(other.y));
        i64::from(width.max(0)) * i64::from(height.max(0))
    }

    /// Squared distance from a point to the nearest point of the rectangle.
    fn distance(self, x: i32, y: i32) -> i128 {
        let dx = i64::from(x)
            - i64::from(x).clamp(self.x.into(), i64::from(self.right()).max(self.x.into()));
        let dy = i64::from(y)
            - i64::from(y).clamp(self.y.into(), i64::from(self.bottom()).max(self.y.into()));
        i128::from(dx) * i128::from(dx) + i128::from(dy) * i128::from(dy)
    }
}

/// A connected monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Monitor {
    /// Identity that survives restarts and reconnecting.
    pub id: String,
    pub work: Rect,
    pub dpi: u32,
    pub primary: bool,
}

/// A position as stored: relative to the work area of its monitor, in that monitor's pixels.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub monitor: String,
    pub dpi: u32,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// Physical pixels of a logical length.
pub fn scale(logical: i32, dpi: u32) -> i32 {
    rescale(logical, BASE_DPI, dpi)
}

fn rescale(value: i32, from: u32, to: u32) -> i32 {
    let from = i64::from(if from == 0 { BASE_DPI } else { from });
    let to = i64::from(if to == 0 { BASE_DPI } else { to });
    let scaled = (i64::from(value) * to + from / 2 * i64::from(value.signum())) / from;
    i32::try_from(scaled).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// Records where the user put a note. `None` without monitors. Call it only when the user moves or
/// resizes a note, so that the position of a missing monitor is kept. For a rolled-up note pass the
/// size it has when rolled down.
pub fn store(rect: Rect, monitors: &[Monitor]) -> Option<Stored> {
    let monitor = monitor_of(rect, monitors)?;
    Some(Stored {
        monitor: monitor.id.clone(),
        dpi: monitor.dpi,
        x: rect.x.saturating_sub(monitor.work.x),
        y: rect.y.saturating_sub(monitor.work.y),
        width: rect.width,
        height: rect.height,
    })
}

/// Where a stored note goes now. `None` without monitors.
///
/// On its own monitor the title strip is kept inside the work area. If that monitor is missing the
/// whole note goes inside the primary work area.
pub fn place(stored: &Stored, monitors: &[Monitor]) -> Option<Rect> {
    let own = monitors.iter().find(|m| m.id == stored.monitor);
    let monitor = own.or_else(|| primary(monitors))?;
    let size = |value: i32| rescale(value, stored.dpi, monitor.dpi);
    let (width, height) = fit_size(size(stored.width), size(stored.height), monitor);
    let rect = Rect {
        x: monitor.work.x.saturating_add(size(stored.x)),
        y: monitor.work.y.saturating_add(size(stored.y)),
        width,
        height,
    };
    Some(match own {
        Some(_) => clamp_strip(rect, monitor),
        None => clamp_whole(rect, monitor.work),
    })
}

/// Brings the title strip of a window back inside a work area, for example after a display
/// change. A strip that is already inside one is left alone.
pub fn keep_reachable(rect: Rect, monitors: &[Monitor]) -> Rect {
    match monitor_of(rect, monitors) {
        Some(monitor) => clamp_strip(rect, monitor),
        None => rect,
    }
}

/// A new note of the default size next to the cursor, inside its monitor's work area.
pub fn near_cursor(cursor: (i32, i32), monitors: &[Monitor]) -> Option<Rect> {
    let monitor = monitors
        .iter()
        .min_by_key(|m| m.work.distance(cursor.0, cursor.1))?;
    let (width, height) = fit_size(
        scale(DEFAULT_SIZE.0, monitor.dpi),
        scale(DEFAULT_SIZE.1, monitor.dpi),
        monitor,
    );
    let rect = Rect {
        x: cursor.0,
        y: cursor.1,
        width,
        height,
    };
    Some(clamp_whole(rect, monitor.work))
}

fn primary(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors.iter().find(|m| m.primary).or(monitors.first())
}

/// The monitor that shows most of the title strip, else the nearest one.
fn monitor_of(rect: Rect, monitors: &[Monitor]) -> Option<&Monitor> {
    let strip = |m: &Monitor| Rect {
        height: scale(STRIP_HEIGHT, m.dpi),
        ..rect
    };
    let center = rect.x.saturating_add(rect.width / 2);
    monitors
        .iter()
        .min_by_key(|m| (-strip(m).overlap(m.work), m.work.distance(center, rect.y)))
}

/// At least the minimum, at most the work area.
fn fit_size(width: i32, height: i32, monitor: &Monitor) -> (i32, i32) {
    let fit = |value: i32, min: i32, max: i32| value.max(scale(min, monitor.dpi)).min(max.max(1));
    (
        fit(width, MIN_SIZE.0, monitor.work.width),
        fit(height, MIN_SIZE.1, monitor.work.height),
    )
}

fn clamp_strip(rect: Rect, monitor: &Monitor) -> Rect {
    let strip = scale(STRIP_HEIGHT, monitor.dpi).min(rect.height);
    let moved = clamp_whole(
        Rect {
            height: strip,
            ..rect
        },
        monitor.work,
    );
    Rect {
        x: moved.x,
        y: moved.y,
        ..rect
    }
}

/// Moves `rect` inside `work`; a too large one starts at the top left.
fn clamp_whole(rect: Rect, work: Rect) -> Rect {
    Rect {
        x: rect
            .x
            .min(work.right().saturating_sub(rect.width))
            .max(work.x),
        y: rect
            .y
            .min(work.bottom().saturating_sub(rect.height))
            .max(work.y),
        ..rect
    }
}
