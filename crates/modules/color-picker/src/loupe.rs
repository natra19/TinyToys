//! The magnifier window: what it shows and where it goes.

use std::cell::Cell;
use std::rc::Rc;

use slint::{ComponentHandle, Image, PhysicalPosition, Rgb8Pixel, SharedPixelBuffer};
use tt_core::color::loupe::{Look, Pixels, enlarge, place};
use tt_core::color::{format, parse_hex};
use tt_core::settings::ColorFormat;
use tt_core::{Appearance, Rgb};
use tt_ui::{ToolWindow, apply_theme, create_tool_window};
use tt_win::screen_pick::{place_loupe, style_loupe};
use tt_win::window_style::{Monitor, Point};

use crate::native;
use crate::ui::{LoupeWindow, Tokens};

/// What the overlay saw last.
#[derive(Clone, Copy)]
pub(crate) struct Frame {
    pub(crate) at: Point,
    pub(crate) monitor: Monitor,
    pub(crate) pixels: Pixels,
}

/// Sizes in physical pixels of one monitor, and the top left corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Geometry {
    pub(crate) at: Point,
    pub(crate) size: (i32, i32),
    pub(crate) picture: usize,
    pub(crate) ring: usize,
}

/// Logical sizes, read from the tokens.
#[derive(Clone, Copy)]
pub(crate) struct Sizes {
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) picture: f32,
    pub(crate) gap: f32,
    pub(crate) ring: f32,
}

/// Beside the cursor at the monitor's scale, flipping at its edges.
pub(crate) fn geometry(cursor: Point, monitor: &Monitor, sizes: &Sizes) -> Geometry {
    let scale = monitor.dpi as f32 / 96.0;
    let px = |logical: f32| (logical * scale).round() as i32;
    let size = (px(sizes.width), px(sizes.height));
    let bounds = monitor.bounds;
    let (x, y) = place(
        (cursor.x, cursor.y),
        size,
        px(sizes.gap),
        (bounds.x, bounds.y, bounds.width, bounds.height),
    );
    Geometry {
        at: Point { x, y },
        size,
        picture: px(sizes.picture).max(0) as usize,
        ring: px(sizes.ring).max(1) as usize,
    }
}

pub(crate) struct Loupe {
    window: LoupeWindow,
    handle: Rc<Cell<Option<isize>>>,
    at: Rc<Cell<Point>>,
    shown: Cell<bool>,
}

impl Loupe {
    /// A hidden magnifier; [`Self::show`] fills, places and shows it.
    pub(crate) fn new(appearance: &Appearance) -> Result<Self, slint::PlatformError> {
        // no taskbar button and no activation from the first frame
        let window = create_tool_window(ToolWindow::Inactive, LoupeWindow::new)?;
        apply_theme!(&window, appearance);
        Ok(Self {
            window,
            handle: Rc::default(),
            at: Rc::default(),
            shown: Cell::new(false),
        })
    }

    #[cfg(test)]
    pub(crate) fn window(&self) -> &LoupeWindow {
        &self.window
    }

    pub(crate) fn set_theme(&self, appearance: &Appearance) {
        apply_theme!(&self.window, appearance);
    }

    fn sizes(&self) -> Sizes {
        let tokens = self.window.global::<Tokens<'_>>();
        Sizes {
            width: tokens.get_loupe_width(),
            height: tokens.get_loupe_height(),
            picture: tokens.get_loupe_image(),
            gap: tokens.get_loupe_gap(),
            ring: tokens.get_stroke(),
        }
    }

    fn look(&self, ring_width: usize) -> Look {
        let tokens = self.window.global::<Tokens<'_>>();
        let rgb = |color: slint::Color| Rgb(color.red(), color.green(), color.blue());
        Look {
            off_screen: rgb(tokens.get_off_art()),
            ring: rgb(tokens.get_loupe_ring()),
            ring_edge: rgb(tokens.get_loupe_ring_edge()),
            ring_width,
        }
    }

    /// Draws `frame` with `cells` per side and moves beside its cursor. The position is set
    /// before the first show, so that the window never appears elsewhere.
    pub(crate) fn show(
        &self,
        frame: &Frame,
        cells: usize,
        code_format: ColorFormat,
    ) -> Result<(), slint::PlatformError> {
        let geometry = geometry(frame.at, &frame.monitor, &self.sizes());
        self.draw(frame, cells, code_format, &geometry);
        self.at.set(geometry.at);
        match self.handle.get() {
            Some(handle) => place_loupe(handle, geometry.at),
            None if !self.shown.get() => self.first_show(geometry.at)?,
            // the native window is on its way; it goes to `at` once it is there
            None => {}
        }
        Ok(())
    }

    fn draw(&self, frame: &Frame, cells: usize, code_format: ColorFormat, geometry: &Geometry) {
        let side = geometry.picture;
        let bytes = enlarge(&frame.pixels, cells, side, &self.look(geometry.ring));
        let side32 = u32::try_from(side).unwrap_or(0);
        let buffer = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(&bytes, side32, side32);
        self.window.set_picture(Image::from_rgb8(buffer));
        self.window
            .set_picture_pixels(i32::try_from(side).unwrap_or(0));
        // the cursor is always on a monitor, so there is a centre pixel
        let color = frame.pixels.center().unwrap_or(Rgb(0, 0, 0));
        self.window
            .set_swatch(slint::Color::from_rgb_u8(color.0, color.1, color.2));
        self.window.set_code(format(color, code_format).into());
    }

    /// The colour under the cursor as last drawn, in the code format given.
    pub(crate) fn redraw_code(&self, code_format: ColorFormat) {
        let swatch = self.window.get_swatch();
        let hex = format!(
            "#{:02X}{:02X}{:02X}",
            swatch.red(),
            swatch.green(),
            swatch.blue()
        );
        if let Some(color) = parse_hex(&hex) {
            self.window.set_code(format(color, code_format).into());
        }
    }

    fn first_show(&self, at: Point) -> Result<(), slint::PlatformError> {
        self.window
            .window()
            .set_position(PhysicalPosition::new(at.x, at.y));
        self.window.show()?;
        self.shown.set(true);
        let (slot, latest) = (self.handle.clone(), self.at.clone());
        native::when_made(&self.window, move |window, handle| {
            if let Err(error) = style_loupe(handle) {
                tracing::warn!(%error, "magnifier not styled");
            }
            place_loupe(handle, latest.get());
            slot.set(Some(handle));
            window.window().request_redraw();
        });
        Ok(())
    }
}

impl Drop for Loupe {
    fn drop(&mut self) {
        if let Err(error) = self.window.hide() {
            tracing::warn!(%error, "magnifier not hidden");
        }
    }
}

#[cfg(test)]
mod tests;
