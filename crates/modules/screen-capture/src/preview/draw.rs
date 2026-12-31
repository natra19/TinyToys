//! Painting the preview: the visible part, the overview, the marks of the joins and everything
//! that lies over the picture.

use slint::{ComponentHandle, ModelRc, VecModel};
use tt_core::capture::picture::BYTES_PER_PIXEL;
use tt_core::capture::{Picture, Rect};
use tt_win::png_file;

use super::paint::{part, paste, zoomed};
use super::view::{Overview, Places, View};
use super::{Canvas, Mode, size_text};
use crate::annotate::bar_state;
use crate::output::resample::{Window, image};
use crate::render::RenderError;
use crate::ui::{PreviewFrame, PreviewMark, PreviewPoint, PreviewText, PreviewWindow};

/// Logical pixels around the picture.
const PADDING: f32 = 12.0;
/// Logical width of the overview.
const OVERVIEW_WIDTH: f32 = 64.0;
/// Rows of the overview painted at once, so that a long picture is never flattened in one.
const OVERVIEW_ROWS: u32 = 32;

impl Canvas {
    /// Brings the tiles up to what was drawn or cropped since the last paint. `true` when the
    /// crop changed, so that the texts about the picture are out of date.
    pub(super) fn follow(&mut self) -> bool {
        let crop = self.editor.document().crop();
        let size = self.editor.document().output_size();
        let cropped = crop != self.crop || size != self.view.picture;
        if cropped {
            self.crop = crop;
            let old = self.view;
            self.view = View::new(size, old.canvas, old.padding);
            self.view.factor = factor(crop, size);
            if !old.fits_width {
                self.view.set_zoom(old.zoom, (0, old.padding));
            }
            self.places = Places::new(&self.shot.marks, crop.top() as u32, crop.height)
                .scaled(self.view.factor.1);
            self.tiles.clear();
            self.overview_room = (0, 0);
            self.stale.clear();
        }
        let (scene, text) = self.editor.scene();
        match self.tracker.changed(scene, text) {
            Ok(dirty) if !cropped => {
                let (scene, text) = self.editor.scene();
                if let Err(error) = self.tiles.update(scene, &dirty, text) {
                    tracing::warn!(%error, "a capture was not repainted");
                    self.tiles.clear();
                }
                self.stale.extend(dirty);
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the drawings were not followed"),
        }
        cropped
    }

    fn overview_window(&self) -> Window {
        Window {
            zoom: self.overview.scale * self.view.factor.0,
            zoom_y: self.overview.scale * self.view.factor.1,
            x: 0,
            y: 0,
            width: self.overview.size.0,
            height: self.overview.size.1,
        }
    }

    /// Paints `area` of the overview into its kept pixels.
    fn paint_overview(&mut self, area: Window) -> Result<(), RenderError> {
        let whole = self.overview_window();
        let (scene, text) = self.editor.scene();
        for y in (area.y..area.y + area.height).step_by(OVERVIEW_ROWS as usize) {
            let piece = Window {
                y,
                height: OVERVIEW_ROWS.min(area.y + area.height - y),
                ..area
            };
            let pixels = part(scene, piece, text)?;
            paste(&mut self.overview_pixels, whole, &pixels, piece);
        }
        Ok(())
    }

    /// A new overview for `room`, or the drawn places of the one there is. `true` when its
    /// picture changed.
    fn follow_overview(&mut self, room: (u32, u32)) -> bool {
        if self.overview_room != room && room.1 > 0 {
            self.overview_room = room;
            self.overview = Overview::new(self.view.picture, room);
            self.stale.clear();
            let whole = self.overview_window();
            self.overview_pixels =
                vec![0; whole.width as usize * whole.height as usize * BYTES_PER_PIXEL];
            if let Err(error) = self.paint_overview(whole) {
                tracing::warn!(%error, "no overview of a capture");
            }
            return true;
        }
        let busy = self.editor.dragging() || self.stale.is_empty();
        if busy || self.overview_pixels.is_empty() {
            return false;
        }
        let whole = self.overview_window();
        let (crop, zooms, size) = (self.crop, (whole.zoom, whole.zoom_y), self.overview.size);
        for rect in std::mem::take(&mut self.stale) {
            if let Some(area) = zoomed(rect, crop, zooms, size)
                && let Err(error) = self.paint_overview(area)
            {
                tracing::warn!(%error, "the overview was not repainted");
            }
        }
        true
    }
}

pub(super) fn refresh(window: &PreviewWindow, canvas: &mut Canvas) {
    let scale = window.window().scale_factor();
    let px = |logical: f32| (logical * scale).round().max(0.0) as u32;
    if canvas.follow() {
        set_texts(window, canvas);
    }
    set_drawing(window, canvas, scale);
    let size = (
        px(window.get_canvas_width()),
        px(window.get_canvas_height()),
    );
    if size.0 == 0 || size.1 == 0 {
        return;
    }
    canvas.view.padding = px(PADDING);
    if canvas.view.canvas != size {
        canvas.view.resize(size);
    }
    let logical = |physical: u32| physical as f32 / scale;

    let room = (px(OVERVIEW_WIDTH), px(window.get_minimap_room()));
    if canvas.follow_overview(room) {
        set_overview(window, canvas, scale);
    }

    let view = canvas.view;
    let (scene, text) = canvas.editor.scene();
    match canvas.tiles.paint(scene, &view, text) {
        Ok(pixels) => {
            let seen = view.seen();
            window.set_picture(image(seen.0, seen.1, &pixels));
            let origin = view.origin();
            window.set_picture_x(logical(origin.0));
            window.set_picture_y(logical(origin.1));
            window.set_picture_width(logical(seen.0));
            window.set_picture_height(logical(seen.1));
        }
        Err(error) => tracing::warn!(%error, "a capture was not painted"),
    }
    set_gutter(window, canvas, scale);
    // what lies over the picture follows the view that was just painted
    set_drawing(window, canvas, scale);
    let (top, height) = canvas.overview.view_box(&view, px(8.0));
    window.set_box_y(logical(top));
    window.set_box_height(logical(height));
    window.set_zoom(view.zooms().1 as f32);
    window.set_zoom_text(format!("{}%", view.percent()).into());
    window.set_fit_width(view.fits_width);
    window.set_actual_size(!view.fits_width && view.percent() == 100);
}

fn set_overview(window: &PreviewWindow, canvas: &Canvas, scale: f32) {
    let (width, height) = canvas.overview.size;
    window.set_minimap(image(width, height, &canvas.overview_pixels));
    window.set_minimap_width(width as f32 / scale);
    window.set_minimap_height(height as f32 / scale);
    let marks: Vec<PreviewMark> = canvas
        .places
        .rows()
        .iter()
        .map(|&(top, bottom)| PreviewMark {
            y: (f64::from(top) * canvas.overview.scale) as f32 / scale,
            height: ((f64::from(bottom - top) * canvas.overview.scale) as f32 / scale).max(2.0),
        })
        .collect();
    window.set_minimap_marks(ModelRc::new(VecModel::from(marks)));
}

fn set_gutter(window: &PreviewWindow, canvas: &Canvas, scale: f32) {
    let view = canvas.view;
    let marks: Vec<PreviewMark> = canvas
        .places
        .rows()
        .iter()
        .filter_map(|&(top, bottom)| {
            let on_screen = |row: u32| {
                f64::from(row) * view.zoom - f64::from(view.scroll.1) + f64::from(view.origin().1)
            };
            let (from, to) = (on_screen(top), on_screen(bottom));
            (to > 0.0 && from < f64::from(view.canvas.1)).then(|| PreviewMark {
                y: from as f32 / scale,
                height: ((to - from) as f32 / scale).max(4.0),
            })
        })
        .collect();
    window.set_gutter_marks(ModelRc::new(VecModel::from(marks)));
}

/// Output pixels for one pixel of the crop, across and down.
pub(super) fn factor(crop: Rect, size: (u32, u32)) -> (f64, f64) {
    (
        f64::from(size.0) / f64::from(crop.width.max(1)),
        f64::from(size.1) / f64::from(crop.height.max(1)),
    )
}

/// Furthest from the canvas, in screen pixels, that anything is laid: the software renderer
/// panics past 32,767, and a long capture zoomed in reaches far beyond that.
const REACH: f64 = 16_000.0;

fn within(at: f64) -> f64 {
    at.clamp(-REACH, REACH)
}

fn frame(canvas: &Canvas, rect: Rect, scale: f32) -> PreviewFrame {
    let (x, y, width, height) = canvas.canvas_rect(rect);
    let (right, bottom) = (within(x + width), within(y + height));
    let (x, y) = (within(x), within(y));
    let (width, height) = (right - x, bottom - y);
    let logical = |physical: f64| physical as f32 / scale;
    PreviewFrame {
        x: logical(x),
        y: logical(y),
        width: logical(width),
        height: logical(height),
    }
}

fn one<T: Clone + 'static>(item: Option<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(item.into_iter().collect::<Vec<_>>()))
}

/// The mode, the bar and the grips, frames and text box over the picture.
fn set_drawing(window: &PreviewWindow, canvas: &mut Canvas, scale: f32) {
    let drawing = matches!(canvas.mode, Mode::Draw);
    window.set_cropping(matches!(canvas.mode, Mode::Crop(_)));
    set_resize(window, canvas);
    let mut bar = bar_state(&canvas.editor.controls());
    match canvas.mode {
        Mode::Crop(_) => bar.tool = "crop".into(),
        Mode::Resize(_) => bar.tool = "resize".into(),
        Mode::Draw if canvas.hand => bar.tool = "hand".into(),
        Mode::Draw => {}
    }
    window.set_bar(bar);
    let outline = drawing.then(|| canvas.editor.outline()).flatten();
    window.set_outlines(one(outline.map(|rect| frame(canvas, rect, scale))));
    let (points, crop) = match &canvas.mode {
        Mode::Crop(crop) => (crop.handles().to_vec(), Some(crop.rect())),
        Mode::Draw => (canvas.editor.grip_points(), None),
        Mode::Resize(_) => (Vec::new(), None),
    };
    let grips: Vec<PreviewPoint> = points
        .into_iter()
        .map(|p| {
            let (x, y) = canvas.canvas_at(p);
            PreviewPoint {
                x: within(x) as f32 / scale,
                y: within(y) as f32 / scale,
            }
        })
        .collect();
    window.set_grips(ModelRc::new(VecModel::from(grips)));
    window.set_crop_frames(one(crop.map(|rect| frame(canvas, rect, scale))));
    let cropped = crop.map(|r| canvas.editor.document().scaled(r.width, r.height));
    window.set_crop_size_text(
        cropped
            .map_or_else(String::new, |(w, h)| size_text(w, h))
            .into(),
    );
    set_text_box(window, canvas, scale);
}

/// The fields of the resize panel and what they come to.
fn set_resize(window: &PreviewWindow, canvas: &Canvas) {
    let Mode::Resize(sizing) = &canvas.mode else {
        window.set_resizing(false);
        return;
    };
    // only what differs, so that the field being typed in keeps its cursor
    if window.get_resize_width() != sizing.width.as_str() {
        window.set_resize_width(sizing.width.as_str().into());
    }
    if window.get_resize_height() != sizing.height.as_str() {
        window.set_resize_height(sizing.height.as_str().into());
    }
    window.set_resize_lock(sizing.lock);
    let (result, error) = match sizing.target() {
        Ok((w, h)) => (format!("Result: {} px", size_text(w, h)), ""),
        Err(why) => (String::new(), why),
    };
    window.set_resize_result(result.into());
    window.set_resize_error(error.into());
    window.set_resize_note(sizing.note().into());
    window.set_resizing(true);
}

/// The box is set up once; afterwards only its place follows the view.
fn set_text_box(window: &PreviewWindow, canvas: &mut Canvas, scale: f32) {
    let text = canvas.editor.text_box();
    if let Some(text) = &text {
        window.set_text_frame(frame(canvas, text.rect, scale));
    }
    let serial = text.as_ref().map(|t| t.serial);
    if serial == canvas.text_serial {
        return;
    }
    canvas.text_serial = serial;
    if serial.is_none() {
        canvas.composing = false;
        window.invoke_grab_focus();
    }
    window.set_texts(one(text.map(|text| {
        let [r, g, b] = text.colour;
        PreviewText {
            initial: text.initial.as_str().into(),
            backdrop: image(
                text.background.width(),
                text.background.height(),
                text.background.bgra(),
            ),
            px: text.px as i32,
            // the side room of the GDI text
            side: (text.px / 8) as i32,
            ink: slint::Color::from_rgb_u8(r, g, b),
        }
    })));
}

/// The size and the estimate of the file, after a crop.
pub(super) fn set_texts(window: &PreviewWindow, canvas: &Canvas) {
    let document = canvas.editor.document();
    let crop = document.crop();
    let (width, height) = document.output_size();
    window.set_size_text(size_text(width, height).into());
    let pixels = |w: u32, h: u32| f64::from(w) * f64::from(h);
    let share = pixels(width, height) / pixels(crop.width, crop.height).max(1.0);
    window.set_file_text(estimate(canvas.editor.base(), crop, share).into());
    window.set_check_text(canvas.places.label().into());
}

/// `PNG, about 1.8 MB`, from a few strips spread over the picture: encoding all of a long one
/// only to say its size would take seconds.
fn estimate(base: &Picture, crop: Rect, share: f64) -> String {
    const STRIPS: u32 = 8;
    const ROWS: u32 = 16;
    let (left, width) = (crop.left() as usize, crop.width as usize);
    let stride = base.width() as usize * BYTES_PER_PIXEL;
    let strips = STRIPS.min(crop.height.div_ceil(ROWS));
    let mut sample = Vec::new();
    for strip in 0..strips {
        let first = crop.top() as u32 + (crop.height.saturating_sub(ROWS) / strips.max(1)) * strip;
        for row in first..(first + ROWS).min(crop.bottom() as u32) {
            let start = row as usize * stride + left * BYTES_PER_PIXEL;
            sample.extend_from_slice(&base.bgra()[start..start + width * BYTES_PER_PIXEL]);
        }
    }
    let rows = (sample.len() / (width * BYTES_PER_PIXEL).max(1)) as u32;
    let encoded = png_file::encode(crop.width, rows, |bands| bands.write(&sample));
    match encoded {
        Ok(bytes) => {
            let whole = bytes.len() as u64 * u64::from(crop.height) / u64::from(rows.max(1));
            // about as much per pixel after a resize
            about((whole as f64 * share) as u64)
        }
        Err(_) => "PNG".to_owned(),
    }
}

fn about(bytes: u64) -> String {
    if bytes >= 950_000 {
        format!("PNG, about {:.1} MB", bytes as f64 / 1_000_000.0)
    } else {
        format!("PNG, about {} KB", (bytes / 1000).max(1))
    }
}
