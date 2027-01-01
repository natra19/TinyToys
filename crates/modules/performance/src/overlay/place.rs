//! Which monitor, which anchor, scaled offsets and clamping in physical pixels.

use tt_core::settings::{OverlayCorner, OverlayMonitor};
use tt_win::window_style::{Point, Rect};

/// Distance from the edges of the monitor's full bounds, in physical pixels.
pub const MARGIN: i32 = 12;
const BASE_DPI: f32 = 96.0;

/// One monitor as the overlay needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The device path. Never log it.
    pub path: String,
    pub bounds: Rect,
    pub primary: bool,
    /// Effective DPI of this monitor (96 = 100%).
    pub dpi: u32,
}

/// The fixed monitor, or that of the active window; the primary one if it is not there.
/// `None` only without any monitor.
pub fn choose<'a>(
    screens: &'a [Screen],
    setting: &OverlayMonitor,
    active: Option<&str>,
) -> Option<&'a Screen> {
    let wanted = match setting {
        OverlayMonitor::Active => active,
        OverlayMonitor::Device(path) => Some(path.as_str()),
    };
    screens
        .iter()
        .find(|screen| Some(screen.path.as_str()) == wanted)
        .or_else(|| screens.iter().find(|screen| screen.primary))
        .or_else(|| screens.first())
}

/// Top left of a window of `size` (width, height) in physical pixels at `corner` of `bounds`,
/// shifted by logical `(offset_x, offset_y)` scaled once at `dpi` and clamped inside `bounds`.
/// Stored offsets are never modified by clamping.
pub fn position(
    bounds: Rect,
    size: (i32, i32),
    corner: OverlayCorner,
    offset_x: i32,
    offset_y: i32,
    dpi: u32,
) -> Point {
    let left = bounds.x + MARGIN;
    let center_x = bounds.x + (bounds.width - size.0) / 2;
    let right = bounds.x + bounds.width - MARGIN - size.0;
    let top = bounds.y + MARGIN;
    let middle_y = bounds.y + (bounds.height - size.1) / 2;
    let bottom = bounds.y + bounds.height - MARGIN - size.1;
    let (base_x, base_y) = match corner {
        OverlayCorner::TopLeft => (left, top),
        OverlayCorner::TopCenter => (center_x, top),
        OverlayCorner::TopRight => (right, top),
        OverlayCorner::MiddleLeft => (left, middle_y),
        OverlayCorner::MiddleRight => (right, middle_y),
        OverlayCorner::BottomLeft => (left, bottom),
        OverlayCorner::BottomCenter => (center_x, bottom),
        OverlayCorner::BottomRight => (right, bottom),
    };
    let scale = (dpi.max(48) as f32) / BASE_DPI;
    let dx = (offset_x as f32 * scale).round() as i32;
    let dy = (offset_y as f32 * scale).round() as i32;
    let max_x = (bounds.x + bounds.width - size.0).max(bounds.x);
    let max_y = (bounds.y + bounds.height - size.1).max(bounds.y);
    Point {
        x: (base_x + dx).clamp(bounds.x, max_x),
        y: (base_y + dy).clamp(bounds.y, max_y),
    }
}

#[cfg(test)]
mod tests;
