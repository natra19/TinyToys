//! Zoom, scroll, the overview and the places to check: arithmetic only.
//!
//! "Scaled" coordinates are screen pixels of the whole zoomed picture, "picture" coordinates its
//! own pixels after the crop.

use tt_core::capture::stitch::Mark;

pub(crate) const MIN_ZOOM: f64 = 0.10;
pub(crate) const MAX_ZOOM: f64 = 4.0;
/// The steps of Zoom in and Zoom out.
const STEPS: [u32; 12] = [10, 25, 33, 50, 67, 75, 100, 125, 150, 200, 300, 400];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    pub picture: (u32, u32),
    /// Pixels of that picture for one of the capture, across and down: a resize.
    pub factor: (f64, f64),
    /// The canvas in screen pixels.
    pub canvas: (u32, u32),
    /// Screen pixels around the picture.
    pub padding: u32,
    pub zoom: f64,
    /// Follows the canvas width.
    pub fits_width: bool,
    pub scroll: (u32, u32),
}

impl View {
    pub(crate) fn new(picture: (u32, u32), canvas: (u32, u32), padding: u32) -> Self {
        let mut view = Self {
            picture,
            factor: (1.0, 1.0),
            canvas,
            padding,
            zoom: 1.0,
            fits_width: true,
            scroll: (0, 0),
        };
        view.fit_width();
        view
    }

    /// Screen pixels for one pixel of the capture, across and down.
    pub(crate) fn zooms(&self) -> (f64, f64) {
        (self.zoom * self.factor.0, self.zoom * self.factor.1)
    }

    fn room(&self) -> (u32, u32) {
        (
            self.canvas.0.saturating_sub(2 * self.padding).max(1),
            self.canvas.1.saturating_sub(2 * self.padding).max(1),
        )
    }

    /// The zoomed picture.
    pub(crate) fn scaled(&self) -> (u32, u32) {
        let side = |length: u32| ((f64::from(length) * self.zoom).round() as u32).max(1);
        (side(self.picture.0), side(self.picture.1))
    }

    /// The part of the zoomed picture that is seen.
    pub(crate) fn seen(&self) -> (u32, u32) {
        let (scaled, room) = (self.scaled(), self.room());
        (scaled.0.min(room.0), scaled.1.min(room.1))
    }

    /// Where that part lies in the canvas: centred across, from the top.
    pub(crate) fn origin(&self) -> (u32, u32) {
        let seen = self.seen();
        (self.canvas.0.saturating_sub(seen.0) / 2, self.padding)
    }

    fn furthest(&self) -> (u32, u32) {
        let (scaled, seen) = (self.scaled(), self.seen());
        (scaled.0 - seen.0, scaled.1 - seen.1)
    }

    pub(crate) fn scroll_to(&mut self, x: i64, y: i64) {
        let most = self.furthest();
        self.scroll = (
            x.clamp(0, i64::from(most.0)) as u32,
            y.clamp(0, i64::from(most.1)) as u32,
        );
    }

    pub(crate) fn scroll_by(&mut self, dx: i64, dy: i64) {
        self.scroll_to(i64::from(self.scroll.0) + dx, i64::from(self.scroll.1) + dy);
    }

    /// One screen of the picture up or down.
    pub(crate) fn page(&mut self, direction: i32) {
        self.scroll_by(0, i64::from(direction) * i64::from(self.seen().1) * 9 / 10);
    }

    pub(crate) fn jump_to_end(&mut self, end: bool) {
        let y = if end { self.furthest().1 } else { 0 };
        self.scroll_to(i64::from(self.scroll.0), i64::from(y));
    }

    /// A new canvas size; a fitted picture follows it.
    pub(crate) fn resize(&mut self, canvas: (u32, u32)) {
        self.canvas = canvas;
        if self.fits_width {
            self.fit_width();
        } else {
            self.scroll_by(0, 0);
        }
    }

    pub(crate) fn fit_width(&mut self) {
        let fitted = f64::from(self.room().0) / f64::from(self.picture.0.max(1));
        // a small picture is not blown up
        self.set_zoom(fitted.min(1.0), (self.canvas.0 / 2, self.padding));
        self.fits_width = true;
    }

    /// Zooms keeping the picture pixel under `anchor` (canvas coordinates) where it is.
    pub(crate) fn set_zoom(&mut self, zoom: f64, anchor: (u32, u32)) {
        let origin = self.origin();
        let at = |anchor: u32, origin: u32, scroll: u32| {
            (f64::from(anchor) - f64::from(origin)).max(0.0) + f64::from(scroll)
        };
        let under = (
            at(anchor.0, origin.0, self.scroll.0) / self.zoom,
            at(anchor.1, origin.1, self.scroll.1) / self.zoom,
        );
        self.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.fits_width = false;
        let origin = self.origin();
        let back = |under: f64, anchor: u32, origin: u32| {
            (under * self.zoom - (f64::from(anchor) - f64::from(origin)).max(0.0)).round() as i64
        };
        let (x, y) = (
            back(under.0, anchor.0, origin.0),
            back(under.1, anchor.1, origin.1),
        );
        self.scroll_to(x, y);
    }

    /// The next step of Zoom in (`1`) or Zoom out (`-1`).
    pub(crate) fn step(&mut self, direction: i32, anchor: (u32, u32)) {
        // a hair of tolerance, so that a step is not taken twice
        let now = self.zoom * 100.0;
        let next = if direction > 0 {
            STEPS.iter().find(|&&s| f64::from(s) > now + 0.5)
        } else {
            STEPS.iter().rev().find(|&&s| f64::from(s) < now - 0.5)
        };
        if let Some(&next) = next {
            self.set_zoom(f64::from(next) / 100.0, anchor);
        }
    }

    pub(crate) fn centre(&self) -> (u32, u32) {
        (self.canvas.0 / 2, self.canvas.1 / 2)
    }

    pub(crate) fn percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }

    /// The row of the picture at the middle of the canvas.
    fn middle(&self) -> f64 {
        (f64::from(self.scroll.1) + f64::from(self.seen().1) / 2.0) / self.zoom
    }

    /// Scrolls so that the picture row is in the middle.
    pub(crate) fn centre_on(&mut self, row: f64) {
        let y = row * self.zoom - f64::from(self.seen().1) / 2.0;
        self.scroll_to(i64::from(self.scroll.0), y.round() as i64);
    }
}

/// The whole picture in a narrow column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Overview {
    pub size: (u32, u32),
    pub scale: f64,
}

impl Overview {
    /// The largest size that fits `room` and shows all of `picture`.
    pub(crate) fn new(picture: (u32, u32), room: (u32, u32)) -> Self {
        let scale = (f64::from(room.0) / f64::from(picture.0.max(1)))
            .min(f64::from(room.1) / f64::from(picture.1.max(1)));
        let side = |length: u32, most: u32| {
            ((f64::from(length) * scale).round() as u32).clamp(1, most.max(1))
        };
        Self {
            size: (side(picture.0, room.0), side(picture.1, room.1)),
            scale,
        }
    }

    /// Top and height of the box of what `view` shows; at least `least` high.
    pub(crate) fn view_box(&self, view: &View, least: u32) -> (u32, u32) {
        let to_overview = self.scale / view.zoom;
        let height = ((f64::from(view.seen().1) * to_overview).round() as u32)
            .max(least)
            .min(self.size.1);
        let top = (f64::from(view.scroll.1) * to_overview).round() as u32;
        (top.min(self.size.1 - height), height)
    }

    /// The picture row a click at `y` means.
    pub(crate) fn row_at(&self, y: u32) -> f64 {
        f64::from(y.min(self.size.1)) / self.scale
    }
}

/// The joins to check, in rows of the cropped picture, top first.
#[derive(Clone, Debug, Default)]
pub(crate) struct Places {
    rows: Vec<(u32, u32)>,
    current: Option<usize>,
}

impl Places {
    /// `top` and `height` of the crop; marks outside it are left out.
    pub(crate) fn new(marks: &[Mark], top: u32, height: u32) -> Self {
        let rows = marks
            .iter()
            .filter(|mark| mark.bottom > top && mark.top < top.saturating_add(height))
            .map(|mark| {
                (
                    mark.top.saturating_sub(top),
                    (mark.bottom - top).min(height),
                )
            })
            .collect();
        Self {
            rows,
            current: None,
        }
    }

    /// The same places in a picture resized by `factor`.
    pub(crate) fn scaled(mut self, factor: f64) -> Self {
        let along = |row: u32| (f64::from(row) * factor).round() as u32;
        for row in &mut self.rows {
            *row = (along(row.0), along(row.1));
        }
        self
    }

    pub(crate) fn rows(&self) -> &[(u32, u32)] {
        &self.rows
    }

    /// `Check N places`, or nothing.
    pub(crate) fn label(&self) -> String {
        match self.rows.len() {
            0 => String::new(),
            1 => "Check 1 place".to_owned(),
            n => format!("Check {n} places"),
        }
    }

    /// F8 and Shift+F8: the next or previous place, round and round. The first jump goes to the
    /// place after (or before) what is in the middle.
    pub(crate) fn jump(&mut self, back: bool, view: &mut View) {
        let count = self.rows.len();
        if count == 0 {
            return;
        }
        let middle = view.middle();
        let next = match self.current {
            Some(at) if back => (at + count - 1) % count,
            Some(at) => (at + 1) % count,
            None if back => self
                .rows
                .iter()
                .rposition(|&(top, _)| f64::from(top) < middle)
                .unwrap_or(count - 1),
            None => self
                .rows
                .iter()
                .position(|&(top, _)| f64::from(top) >= middle)
                .unwrap_or(0),
        };
        self.current = Some(next);
        let (top, bottom) = self.rows[next];
        view.centre_on(f64::from(top + bottom) / 2.0);
    }
}

#[cfg(test)]
mod tests;
