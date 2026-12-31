//! A made-up desktop: a primary monitor and a smaller one on its left, two windows.

use tt_core::capture::document::{TextMask, TextRaster};
use tt_core::capture::{Picture, Point, Rect};

use crate::flow::{Desk, Failure, Monitor, WindowError, WindowInfo};

const PLANNER: isize = 1;
const VAULT: isize = 2;

pub(crate) fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

pub(crate) fn at(x: i32, y: i32) -> Point {
    Point { x, y }
}

/// Every pixel of the desktop says where it is.
pub(crate) fn pixel(x: i32, y: i32) -> [u8; 4] {
    [x.rem_euclid(251) as u8, y.rem_euclid(241) as u8, 90, 255]
}

struct Blocks;

impl TextRaster for Blocks {
    fn rasterise(&mut self, text: &str, px: u32) -> Option<TextMask> {
        let width = (text.chars().count() as u32 * px / 2).max(1);
        let lines = text.split('\n').count() as u32;
        let coverage = vec![255; (width * px * lines) as usize];
        TextMask::new(width, px * lines, coverage)
    }
}

#[derive(Clone)]
pub(crate) struct FakeDesk {
    pub monitors: Vec<Monitor>,
    pub windows: Vec<WindowInfo>,
    /// Optional flat BGRA colour per monitor bounds (for unique-colour masking tests).
    pub monitor_colors: Vec<(Rect, [u8; 4])>,
    /// What a window capture answers.
    pub window_answer: Result<(), WindowError>,
    pub panic_on_window: bool,
    pub no_memory: bool,
}

impl Default for FakeDesk {
    fn default() -> Self {
        Self {
            monitors: vec![
                Monitor {
                    bounds: rect(0, 0, 800, 600),
                    work: rect(0, 0, 800, 560),
                    dpi: 96,
                },
                Monitor {
                    bounds: rect(-400, 0, 400, 300),
                    work: rect(-400, 0, 400, 300),
                    dpi: 96,
                },
            ],
            windows: vec![
                WindowInfo {
                    id: PLANNER,
                    pid: 101,
                    bounds: rect(100, 100, 300, 200),
                    title: "Trip planner".to_owned(),
                    blocked: false,
                    minimized: false,
                    unlisted: false,
                },
                WindowInfo {
                    id: VAULT,
                    pid: 102,
                    bounds: rect(500, 100, 200, 150),
                    title: "Vault".to_owned(),
                    blocked: true,
                    minimized: false,
                    unlisted: false,
                },
            ],
            monitor_colors: Vec::new(),
            window_answer: Ok(()),
            panic_on_window: false,
            no_memory: false,
        }
    }
}

impl FakeDesk {
    fn pixel_for(&self, bounds: Rect, p: Point) -> [u8; 4] {
        self.monitor_colors
            .iter()
            .find(|(r, _)| *r == bounds)
            .map_or_else(|| pixel(p.x, p.y), |(_, color)| *color)
    }
}

impl Desk for FakeDesk {
    fn monitors(&self) -> &[Monitor] {
        &self.monitors
    }

    fn windows(&self) -> &[WindowInfo] {
        &self.windows
    }

    fn picture(&self, area: Rect) -> Result<Picture, Failure> {
        let all: Vec<Rect> = self.monitors.iter().map(|m| m.bounds).collect();
        self.picture_from(area, &all)
    }

    fn picture_from(&self, area: Rect, allowed: &[Rect]) -> Result<Picture, Failure> {
        if self.no_memory {
            return Err(Failure::Memory);
        }
        let mut bytes = Vec::with_capacity((area.width * area.height * 4) as usize);
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                let p = at(x as i32, y as i32);
                let hit = self
                    .monitors
                    .iter()
                    .find(|m| allowed.contains(&m.bounds) && m.bounds.contains(p));
                bytes.extend(match hit {
                    Some(m) => self.pixel_for(m.bounds, p),
                    None => [0; 4],
                });
            }
        }
        Picture::new(area.width, area.height, bytes).ok_or(Failure::Memory)
    }

    /// The window's own pixels are one flat colour.
    fn window_picture(&self, window: isize) -> Result<Picture, WindowError> {
        assert!(!self.panic_on_window, "a fault in a window capture");
        self.window_answer?;
        let bounds = self
            .windows
            .iter()
            .find(|w| w.id == window)
            .ok_or(WindowError::Closed)?
            .bounds;
        let bytes = [7, 8, 9, 255].repeat((bounds.width * bounds.height) as usize);
        Picture::new(bounds.width, bounds.height, bytes).ok_or(WindowError::Unavailable)
    }

    fn raster(&self) -> Box<dyn TextRaster> {
        Box::new(Blocks)
    }
}
