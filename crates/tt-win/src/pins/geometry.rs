//! Where the border goes. Pure: physical pixels in, physical pixels out.

use crate::window_style::Rect;

const BASE_DPI: u32 = 96;
const THICKNESS: std::ops::RangeInclusive<u8> = 1..=8;

/// Logical thickness scaled to the monitor, rounded, never zero.
pub(super) fn thickness_px(logical: u8, dpi: u32) -> i32 {
    let logical = u32::from(logical.clamp(*THICKNESS.start(), *THICKNESS.end()));
    let px = (logical * dpi + BASE_DPI / 2) / BASE_DPI;
    px.max(1) as i32
}

/// What is known about the target window.
#[derive(Debug, Clone, Copy)]
pub(super) struct Shape {
    /// The visible frame.
    pub frame: Rect,
    pub monitor: Rect,
    pub maximised: bool,
    /// Has a title bar, so a maximised one is not a full-screen window.
    pub captioned: bool,
}

fn covers(outer: Rect, inner: Rect) -> bool {
    outer.x <= inner.x
        && outer.y <= inner.y
        && outer.x + outer.width >= inner.x + inner.width
        && outer.y + outer.height >= inner.y + inner.height
}

impl Shape {
    /// The full-screen rule. With a hidden taskbar a maximised window covers the monitor
    /// too, so a maximised one with a title bar does not count.
    pub(super) fn fills_monitor(&self) -> bool {
        covers(self.frame, self.monitor) && !(self.maximised && self.captioned)
    }
}

/// The border window's rectangle; `None` over a full-screen or empty window.
/// Outside the frame, except inside the edge when maximised.
pub(super) fn border_rect(shape: Shape, thickness: i32) -> Option<Rect> {
    let Shape {
        frame, maximised, ..
    } = shape;
    if frame.width <= 0 || frame.height <= 0 {
        return None;
    }
    if shape.fills_monitor() {
        return None;
    }
    if maximised {
        return Some(frame);
    }
    Some(Rect {
        x: frame.x - thickness,
        y: frame.y - thickness,
        width: frame.width + 2 * thickness,
        height: frame.height + 2 * thickness,
    })
}

/// The hole cut out of a `width` by `height` border window, in its own coordinates.
pub(super) fn hole(width: i32, height: i32, thickness: i32) -> Rect {
    Rect {
        x: thickness,
        y: thickness,
        width: (width - 2 * thickness).max(0),
        height: (height - 2 * thickness).max(0),
    }
}

#[cfg(test)]
mod tests;
