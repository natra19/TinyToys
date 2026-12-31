//! Which monitor and which corner, in physical pixels.

use tt_core::settings::{OverlayCorner, OverlayMonitor};
use tt_win::window_style::{Point, Rect};

/// Distance from the edges of the monitor's full bounds, in physical pixels.
pub const MARGIN: i32 = 12;

/// One monitor as the overlay needs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Screen {
    /// The device path. Never log it.
    pub path: String,
    pub bounds: Rect,
    pub primary: bool,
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

/// The top left of a window of `size` (width, height) in that corner of `bounds`.
pub fn position(bounds: Rect, size: (i32, i32), corner: OverlayCorner) -> Point {
    let left = bounds.x + MARGIN;
    let top = bounds.y + MARGIN;
    let right = bounds.x + bounds.width - MARGIN - size.0;
    let bottom = bounds.y + bounds.height - MARGIN - size.1;
    let (x, y) = match corner {
        OverlayCorner::TopLeft => (left, top),
        OverlayCorner::TopRight => (right, top),
        OverlayCorner::BottomLeft => (left, bottom),
        OverlayCorner::BottomRight => (right, bottom),
    };
    Point { x, y }
}

#[cfg(test)]
mod tests;
