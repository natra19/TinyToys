//! Reading pixels around a point, and where a cursor step ends. No Win32 calls.

use tt_core::Rgb;
use tt_core::color::loupe::{Pixels, SIDE};

use crate::window_style::{Point, Rect};

/// One captured monitor: top-down BGRA rows covering `bounds`.
#[derive(Clone, Copy)]
pub(crate) struct Picture<'a> {
    pub(crate) bounds: Rect,
    pub(crate) bgra: &'a [u8],
}

pub(super) fn contains(area: Rect, at: Point) -> bool {
    at.x >= area.x && at.x < area.x + area.width && at.y >= area.y && at.y < area.y + area.height
}

/// The colour at a screen position; `None` outside every picture.
pub(super) fn color_at(pictures: &[Picture<'_>], at: Point) -> Option<Rgb> {
    let picture = pictures.iter().find(|p| contains(p.bounds, at))?;
    let column = (at.x - picture.bounds.x) as usize;
    let row = (at.y - picture.bounds.y) as usize;
    let start = (row * picture.bounds.width as usize + column) * 4;
    let pixel = picture.bgra.get(start..start + 3)?;
    Some(Rgb(pixel[2], pixel[1], pixel[0]))
}

/// The pixels around `at`, which ends up in the middle cell.
pub(crate) fn around(pictures: &[Picture<'_>], at: Point) -> Pixels {
    let half = (SIDE / 2) as i32;
    Pixels::new(std::array::from_fn(|cell| {
        let x = at.x - half + (cell % SIDE) as i32;
        let y = at.y - half + (cell / SIDE) as i32;
        color_at(pictures, Point { x, y })
    }))
}

/// Where a step of (`dx`, `dy`) from `from` ends. A step that leaves every monitor
/// stops at the edge of the monitor it started on, so there are no dead corners.
pub(super) fn step(monitors: &[Rect], from: Point, dx: i32, dy: i32) -> Point {
    let to = Point {
        x: from.x + dx,
        y: from.y + dy,
    };
    if monitors.iter().any(|&m| contains(m, to)) {
        return to;
    }
    match monitors.iter().find(|&&m| contains(m, from)) {
        Some(m) => Point {
            x: to.x.clamp(m.x, m.x + m.width - 1),
            y: to.y.clamp(m.y, m.y + m.height - 1),
        },
        None => from,
    }
}
