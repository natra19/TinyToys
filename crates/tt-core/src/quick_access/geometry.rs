//! The popup's size and place.

#[cfg(test)]
mod tests;

/// The TinyToys rail at the right side, at rest. It opens over the board when pointed at.
pub const RAIL_WIDTH: f32 = 58.0;
/// The search line (y 0..76 inclusive, rule at y 76).
pub const HEADER_HEIGHT: f32 = 77.0;
/// The Pinned / All apps / Recent view row (y 77..125).
pub const VIEWS_HEIGHT: f32 = 48.0;
/// Under the board.
const BOTTOM: f32 = 12.0;
const FEW_HEIGHT: f32 = 416.0;
const STANDARD_HEIGHT: f32 = 600.0;
const MAX_HEIGHT: f32 = 650.0;
const WORK_MARGIN: f32 = 24.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }
}

/// The popup's width, logical, for a main area `main` wide, limited to a work area
/// `work_width` physical pixels wide.
pub fn popup_width(main: f32, rail: bool, work_width: i32, scale: f32) -> f32 {
    let wanted = main + if rail { RAIL_WIDTH } else { 0.0 };
    wanted.min(work_width as f32 / scale - WORK_MARGIN)
}

/// The popup height, logical, chosen once when opening:
/// - `416` for up to 6 loose pins (`few = true`),
/// - `600` for standard boards (including 23 pins), up to `650` when taller at open.
///
/// Always clamped to `work_height / scale - 24`.
pub fn popup_height(few: bool, top: f32, board: f32, work_height: i32, scale: f32) -> f32 {
    let wanted = if few {
        FEW_HEIGHT
    } else {
        (HEADER_HEIGHT + VIEWS_HEIGHT + top + board + BOTTOM).clamp(STANDARD_HEIGHT, MAX_HEIGHT)
    };
    wanted.min(work_height as f32 / scale - WORK_MARGIN)
}

/// A position in physical pixels of the virtual screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

/// The popup rectangle in physical pixels as `(x, y, width, height)`: centred in the work
/// area `(left, top, right, bottom)`. `width` and `height` are logical.
pub fn place_popup(
    work: (i32, i32, i32, i32),
    width: f32,
    height: f32,
    scale: f32,
) -> (i32, i32, i32, i32) {
    let physical = |logical: f32| (logical * scale).round() as i32;
    let (left, top, right, bottom) = work;
    let (width, height) = (physical(width), physical(height));
    let x = (left + (right - left - width) / 2).max(left);
    let y = (top + (bottom - top - height) / 2).max(top);
    (x, y, width, height)
}
