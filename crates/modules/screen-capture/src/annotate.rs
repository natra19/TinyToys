//! Drawing on the selection: the tools, the drag under way, the selected shape and the text
//! being typed, over a [`Document`]. Places come in as desktop pixels; the document holds
//! pixels of the base picture, which starts at `origin`.

mod bar;
mod drag;
mod picker;
mod samples;
mod screen;
mod shot;
mod text;

use std::sync::Arc;

use tt_core::capture::document::{
    Annotation, Colour, Document, HideStyle, MAX_CELL, MIN_CELL, ShapeId, Style, TextRaster, Width,
};
use tt_core::capture::geometry::scale_px;
use tt_core::capture::{Picture, Point, Rect};
use tt_win::capture_overlay::Cursor;

use crate::flow::Action;
use crate::render::{Scene, TextCache, View};
pub(crate) use bar::{BarValues, Keyed, action, keyed};
pub(crate) use drag::Drag;
pub(crate) use picker::{Panel, Pick, has_edge, options};
pub(crate) use samples::bar_state;
pub(crate) use text::TextBox;
use text::TextEdit;

/// How near a shape or grip the pointer must be, at 100 %.
const REACH: u32 = 6;
/// Side of a drawn grip, at 100 %.
const GRIP: u32 = 8;
/// One step of the pixelate cell, at 100 %.
const CELL_STEP: u32 = 4;
/// The blur strengths, at 100 %.
const SIGMAS: [u32; 3] = [8, 16, 28];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tool {
    Select,
    #[default]
    Arrow,
    Box,
    Ellipse,
    Line,
    Pen,
    Text,
    Highlight,
    Number,
    Hide,
    Crop,
}

/// What the editor remembers between captures, in memory only.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prefs {
    pub tool: Tool,
    pub style: Style,
    pub pixelate: bool,
    pub cell: u32,
    pub blur: bool,
    pub sigma: u32,
    /// The style each tool was left with, by the tool's place.
    pub saved: [Style; 11],
    /// Custom colours taken, newest first.
    pub recent: [Option<[u8; 3]>; 5],
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            tool: Tool::default(),
            style: Style::default(),
            pixelate: false,
            cell: MIN_CELL + CELL_STEP,
            blur: false,
            sigma: SIGMAS[1],
            saved: {
                let mut saved = [Style::default(); 11];
                saved[Tool::Highlight as usize].colour = Colour::Yellow;
                saved
            },
            recent: [None; 5],
        }
    }
}

impl Prefs {
    fn hide(&self) -> HideStyle {
        if self.blur {
            HideStyle::Blur { sigma: self.sigma }
        } else if self.pixelate {
            HideStyle::Pixelate { cell: self.cell }
        } else {
            HideStyle::Solid
        }
    }

    fn take_hide(&mut self, style: HideStyle) {
        self.pixelate = matches!(style, HideStyle::Pixelate { .. });
        self.blur = matches!(style, HideStyle::Blur { .. });
        match style {
            HideStyle::Pixelate { cell } => self.cell = cell,
            HideStyle::Blur { sigma } => self.sigma = sigma,
            HideStyle::Solid => {}
        }
    }
}

/// What the annotate bar shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Controls {
    pub prefs: Prefs,
    pub panel: Panel,
    pub can_undo: bool,
    pub can_redo: bool,
}

pub(crate) struct Editor {
    base: Arc<Picture>,
    origin: Point,
    document: Document,
    view: View,
    cache: TextCache,
    /// The part of the base picture the view covers: everything that was ever cropped to.
    shown: Rect,
    prefs: Prefs,
    panel: Panel,
    selected: Option<ShapeId>,
    drag: Option<Drag>,
    draft: Option<Annotation>,
    text: Option<TextEdit>,
    /// Counts the text boxes, so that a new one is told from the last.
    texts: u64,
    /// The pointer is over something that can be moved.
    movable: bool,
    /// Grips painted on the overlay, in picture pixels.
    grips: Vec<Rect>,
    /// The selected shape's bounds on the desktop.
    marked: Option<Rect>,
    /// Screen pixels per picture pixel; the preview zooms, the overlay does not.
    zoom: f64,
}

impl Editor {
    /// `crop` is the selection on the desktop, `percent` the scale of its monitor.
    pub(crate) fn new(
        base: Picture,
        origin: Point,
        crop: Rect,
        percent: u32,
        raster: Box<dyn TextRaster>,
        prefs: Prefs,
    ) -> Option<Self> {
        let crop = crop.translated(-origin.x, -origin.y);
        let document = Document::opened_on(base.width(), base.height(), percent, crop)?;
        let mut editor = Self::over(Arc::new(base), document, raster, prefs);
        editor.origin = origin;
        Some(editor)
    }

    /// On a picture that has its document already, in its own pixels.
    pub(crate) fn over(
        base: Arc<Picture>,
        document: Document,
        raster: Box<dyn TextRaster>,
        prefs: Prefs,
    ) -> Self {
        let shown = document.crop();
        Self {
            base,
            origin: Point::default(),
            document,
            view: View::default(),
            cache: TextCache::new(raster),
            shown,
            prefs,
            panel: Panel::Closed,
            selected: None,
            drag: None,
            draft: None,
            text: None,
            texts: 0,
            movable: false,
            grips: Vec::new(),
            marked: None,
            zoom: 1.0,
        }
    }

    pub(crate) fn base(&self) -> &Picture {
        &self.base
    }

    pub(crate) fn document(&self) -> &Document {
        &self.document
    }

    /// What is drawn, with the shape under the pointer, and the cache to draw it with.
    pub(crate) fn scene(&mut self) -> (Scene<'_>, &mut TextCache) {
        let scene = Scene {
            base: &self.base,
            document: &self.document,
            draft: self.draft.as_ref(),
        };
        (scene, &mut self.cache)
    }

    /// Grips and reach keep their size on screen.
    pub(crate) fn set_zoom(&mut self, zoom: f64) {
        self.zoom = zoom;
    }

    pub(crate) fn has_selection(&self) -> bool {
        self.selected.is_some()
    }

    pub(crate) fn prefs(&self) -> Prefs {
        self.prefs
    }

    pub(crate) fn has_drawings(&self) -> bool {
        !self.document.annotations().is_empty()
    }

    pub(crate) fn controls(&self) -> Controls {
        Controls {
            prefs: self.displayed(),
            panel: self.panel,
            can_undo: self.document.can_undo(),
            can_redo: self.document.can_redo(),
        }
    }

    /// The selection, on the desktop.
    pub(crate) fn crop(&self) -> Rect {
        self.document
            .crop()
            .translated(self.origin.x, self.origin.y)
    }

    /// The selection was moved or resized outside the editor.
    pub(crate) fn set_crop(&mut self, rect: Rect) {
        let rect = rect.translated(-self.origin.x, -self.origin.y);
        self.document.set_crop(rect);
        self.shown = self.shown.union(self.document.crop());
    }

    pub(crate) fn marked(&self) -> Option<Rect> {
        self.marked
    }

    pub(crate) fn cursor(&self) -> Cursor {
        if self.movable {
            Cursor::Move
        } else {
            Cursor::Cross
        }
    }

    fn scaled(&self, length: u32) -> u32 {
        scale_px(length, self.document.scale())
    }

    /// A desktop point as a pixel of the picture, kept inside the selection.
    fn inside(&self, at: Point) -> Point {
        self.document.crop().nearest(Point {
            x: at.x.saturating_sub(self.origin.x),
            y: at.y.saturating_sub(self.origin.y),
        })
    }

    /// A command of the annotate bar or its keys.
    pub(crate) fn command(&mut self, action: Action) {
        if !matches!(action, Action::Pick(_)) {
            self.panel = Panel::Closed;
        }
        match action {
            Action::Pick(pick) => self.pick(pick),
            Action::Tool(tool) => {
                self.prefs.saved[self.prefs.tool as usize] = self.prefs.style;
                self.prefs.style = self.prefs.saved[tool as usize];
                self.prefs.tool = tool;
                self.selected = None;
                self.drag = None;
                self.draft = None;
            }
            Action::Colour(colour) => self.restyle(|style| style.colour = colour),
            Action::Width(width) => self.restyle(|style| style.width = width),
            Action::Pixelate(on) => {
                let cell = self.displayed().cell;
                self.set_hide(if on {
                    HideStyle::Pixelate { cell }
                } else {
                    HideStyle::Solid
                });
            }
            Action::Cell(up) => {
                let shown = self.displayed();
                if shown.blur {
                    let at = SIGMAS.iter().position(|&s| s >= shown.sigma).unwrap_or(2);
                    let at = if up {
                        (at + 1).min(2)
                    } else {
                        at.saturating_sub(1)
                    };
                    self.set_hide(HideStyle::Blur { sigma: SIGMAS[at] });
                } else {
                    let cell = if up {
                        shown.cell + CELL_STEP
                    } else {
                        shown.cell.saturating_sub(CELL_STEP)
                    };
                    let cell = cell.clamp(MIN_CELL, MAX_CELL);
                    self.set_hide(HideStyle::Pixelate { cell });
                }
            }
            Action::Undo => {
                self.document.undo();
                self.after_history();
            }
            Action::Redo => {
                self.document.redo();
                self.after_history();
            }
            _ => {}
        }
    }

    fn after_history(&mut self) {
        self.shown = self.shown.union(self.document.crop());
        self.selected = self.selected.filter(|&id| self.document.get(id).is_some());
    }

    /// The selected shape changes, else the next one: looking at an old shape leaves the
    /// start of new ones alone.
    fn restyle(&mut self, change: impl Fn(&mut Style)) {
        let Some(annotation) = self.selected.and_then(|id| self.document.get(id)) else {
            change(&mut self.prefs.style);
            return;
        };
        let (id, mut style) = (annotation.id, annotation.style);
        change(&mut style);
        self.document.restyle(id, style);
    }

    /// `[` and `]`: the strength of a hidden area with the hide tool, else the width.
    pub(crate) fn step_size(&mut self, up: bool) {
        let shown = self.displayed();
        if shown.tool == Tool::Hide {
            if shown.pixelate || shown.blur {
                self.command(Action::Cell(up));
            }
            return;
        }
        let width = match (shown.style.width, up) {
            (Width::Thin, true) | (Width::Thick, false) => Width::Medium,
            (_, true) => Width::Thick,
            (_, false) => Width::Thin,
        };
        self.command(Action::Width(width));
    }

    /// Makes the outputs this size.
    pub(crate) fn resize(&mut self, width: u32, height: u32) {
        if let Err(error) = self.document.resize(width, height) {
            tracing::warn!(%error, "a capture was not resized");
        }
    }

    /// Lets go of the selected shape. `false` when there was none.
    pub(crate) fn deselect(&mut self) -> bool {
        self.movable = false;
        self.selected.take().is_some()
    }

    pub(crate) fn delete(&mut self) {
        if let Some(id) = self.selected.take() {
            self.document.remove(id);
        }
    }

    pub(crate) fn nudge(&mut self, dx: i32, dy: i32) {
        if let Some(id) = self.selected {
            self.document.move_by(id, dx, dy);
        }
    }

    /// `Esc` inside annotating: the text, then the tool. `false` when neither was left to do.
    pub(crate) fn back(&mut self) -> bool {
        if self.typing() {
            self.end_text();
            return true;
        }
        if self.selected.is_none() && self.prefs.tool == Tool::Select {
            return false;
        }
        self.command(Action::Tool(Tool::Select));
        true
    }

    /// Annotating ends; nothing stays selected.
    pub(crate) fn leave(&mut self) {
        self.end_text();
        self.drag = None;
        self.draft = None;
        self.selected = None;
        self.movable = false;
        self.panel = Panel::Closed;
    }

    fn shown_shape(&self) -> Option<&Annotation> {
        let id = self.selected?;
        self.draft
            .as_ref()
            .filter(|d| d.id == id)
            .or_else(|| self.document.get(id))
    }

    /// Where the grips of the selected shape are, in picture pixels.
    pub(crate) fn grip_points(&self) -> Vec<Point> {
        self.shown_shape().map_or_else(Vec::new, |annotation| {
            annotation.grips().into_iter().map(|(_, p)| p).collect()
        })
    }

    /// Shapes without grips are marked by an outline instead.
    pub(crate) fn outline(&mut self) -> Option<Rect> {
        let annotation = self.shown_shape()?.clone();
        if !annotation.shape.grips().is_empty() {
            return None;
        }
        let cache = &mut self.cache;
        let bounds = annotation.bounds(self.document.scale(), &mut |text, px| {
            cache.extent(text, px).unwrap_or_default()
        });
        Some(bounds.translated(self.origin.x, self.origin.y))
    }
}

/// The part `rect` of `picture`, in its own pixels; `None` when it is not all inside.
pub(crate) fn cut(picture: &Picture, rect: Rect) -> Option<Picture> {
    let inside = Rect {
        origin: Point::default(),
        width: picture.width(),
        height: picture.height(),
    };
    if rect.intersect(inside) != Some(rect) {
        return None;
    }
    let stride = picture.width() as usize * 4;
    let row = rect.width as usize * 4;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(row.checked_mul(rect.height as usize)?)
        .ok()?;
    let left = rect.origin.x as usize * 4;
    for line in picture
        .bgra()
        .chunks_exact(stride)
        .skip(rect.origin.y as usize)
        .take(rect.height as usize)
    {
        bytes.extend_from_slice(&line[left..left + row]);
    }
    Picture::new(rect.width, rect.height, bytes)
}
