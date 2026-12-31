//! Drawing and cropping in the preview: pointer and keys go through the view to the editor the
//! overlay uses, or to the crop frame. No window here.

use tt_core::capture::{Point, Rect};

use super::crop::CropFrame;
use super::resize::{Side, Sizing};
use super::{Canvas, Mode};
use crate::annotate::{Keyed, Prefs, Tool, action, keyed};
use crate::flow::{Action, Key};

/// How near a crop handle counts, in screen pixels at 100 %.
const HANDLE_REACH: f64 = 8.0;
/// Arrow keys move shapes and the frame this far with Shift.
const BIG_STEP: i32 = 10;
/// Arrow keys scroll this far, in logical pixels.
const PAN: f32 = 40.0;

/// What the window is asked to do after a change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Asked {
    #[default]
    Nothing,
    Copy,
    Save,
    Pin,
    Read,
    /// Close the window, asking first when something would be lost.
    Close,
}

/// A drag that moves the view: where it began and how far the view was scrolled then.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Panning {
    from: (f64, f64),
    scroll: (u32, u32),
}

/// The pointer on the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pointer {
    Down,
    Move,
    Up,
    Cancel,
}

impl Canvas {
    /// The picture pixel under a place of the canvas, in screen pixels.
    pub(super) fn picture_at(&self, x: f64, y: f64) -> Point {
        let (origin, scroll, zooms) = (self.view.origin(), self.view.scroll, self.view.zooms());
        let along = |at: f64, origin: u32, scroll: u32, zoom: f64, crop: i64| {
            ((at - f64::from(origin) + f64::from(scroll)) / zoom).floor() as i64 + crop
        };
        Point {
            x: along(x, origin.0, scroll.0, zooms.0, self.crop.left()) as i32,
            y: along(y, origin.1, scroll.1, zooms.1, self.crop.top()) as i32,
        }
    }

    /// Where a place of the picture lies on the canvas, in screen pixels.
    pub(super) fn canvas_at(&self, at: Point) -> (f64, f64) {
        let (origin, scroll, zooms) = (self.view.origin(), self.view.scroll, self.view.zooms());
        let along = |at: i32, crop: i64, origin: u32, scroll: u32, zoom: f64| {
            (i64::from(at) - crop) as f64 * zoom - f64::from(scroll) + f64::from(origin)
        };
        (
            along(at.x, self.crop.left(), origin.0, scroll.0, zooms.0),
            along(at.y, self.crop.top(), origin.1, scroll.1, zooms.1),
        )
    }

    pub(super) fn canvas_rect(&self, rect: Rect) -> (f64, f64, f64, f64) {
        let (x, y) = self.canvas_at(rect.origin);
        let zooms = self.view.zooms();
        (
            x,
            y,
            f64::from(rect.width) * zooms.0,
            f64::from(rect.height) * zooms.1,
        )
    }

    /// `x`, `y` in screen pixels of the canvas; `scale` is the window's.
    pub(super) fn pointer(&mut self, what: Pointer, x: f64, y: f64, scale: f32) {
        let at = self.picture_at(x, y);
        let zooms = self.view.zooms();
        let zoom = zooms.0.min(zooms.1);
        let reach = (HANDLE_REACH * f64::from(scale) / zoom).ceil() as u32;
        self.editor.set_zoom(zoom);
        match &mut self.mode {
            Mode::Resize(_) => {}
            Mode::Draw => match what {
                Pointer::Down => self.editor.pressed(at),
                Pointer::Move => self.editor.moved(at),
                Pointer::Up if self.editor.dragging() => self.editor.released(at),
                Pointer::Up => {}
                Pointer::Cancel => self.editor.cancel_drag(),
            },
            Mode::Crop(frame) => match what {
                Pointer::Down => frame.pressed(at, reach),
                Pointer::Move => frame.moved(at),
                Pointer::Up => frame.released(),
                Pointer::Cancel => {
                    frame.cancel();
                }
            },
        }
    }

    /// The hand's drag, in screen pixels of the canvas. The view stops at the picture's edges.
    pub(super) fn pan(&mut self, what: Pointer, x: f64, y: f64) {
        match what {
            Pointer::Down => {
                self.panning = Some(Panning {
                    from: (x, y),
                    scroll: self.view.scroll,
                });
            }
            Pointer::Move => {
                if let Some(Panning { from, scroll }) = self.panning {
                    let to = |scroll: u32, from: f64, at: f64| {
                        i64::from(scroll) + (from - at).round() as i64
                    };
                    self.view
                        .scroll_to(to(scroll.0, from.0, x), to(scroll.1, from.1, y));
                }
            }
            Pointer::Up | Pointer::Cancel => self.panning = None,
        }
    }

    pub(super) fn start_crop(&mut self) {
        self.leave();
        self.mode = Mode::Crop(CropFrame::new(self.editor.document().crop()));
    }

    pub(super) fn apply_crop(&mut self) {
        if let Mode::Crop(frame) = &self.mode {
            self.editor.set_crop(frame.rect());
            self.mode = Mode::Draw;
        }
    }

    pub(super) fn start_resize(&mut self) {
        self.leave();
        let document = self.editor.document();
        let crop = document.crop();
        let sizing = Sizing::new((crop.width, crop.height), document.output_size());
        self.mode = Mode::Resize(sizing);
    }

    /// Does nothing while the fields ask for a size that cannot be had.
    pub(super) fn apply_resize(&mut self) {
        if let Mode::Resize(sizing) = &self.mode
            && let Ok((width, height)) = sizing.target()
        {
            self.editor.resize(width, height);
            self.mode = Mode::Draw;
        }
    }

    fn sizing(&mut self, change: impl FnOnce(&mut Sizing)) {
        if let Mode::Resize(sizing) = &mut self.mode {
            change(sizing);
        }
    }

    pub(super) fn resize_typed(&mut self, side: Side, text: String) {
        self.sizing(|s| s.typed(side, text));
    }

    pub(super) fn resize_percent(&mut self, percent: u32) {
        self.sizing(|s| s.percent(percent));
    }

    pub(super) fn resize_lock(&mut self, lock: bool) {
        self.sizing(|s| s.set_lock(lock));
    }

    /// Back to drawing, with nothing under way; the drawings stay.
    pub(super) fn leave(&mut self) {
        self.editor.leave();
        self.mode = Mode::Draw;
    }

    pub(super) fn take_hand(&mut self) {
        self.leave();
        self.hand = true;
    }

    /// A control of the annotate bar, by its id.
    pub(super) fn control(&mut self, id: &str) -> Asked {
        match id {
            "tool-hand" => self.take_hand(),
            "tool-resize" => self.start_resize(),
            id => {
                if let Some(action) = action(id) {
                    return self.act(action);
                }
            }
        }
        Asked::Nothing
    }

    /// A command of the annotate bar.
    pub(super) fn act(&mut self, action: Action) -> Asked {
        // A command ends the text first; the text box's own end is that and nothing more.
        self.editor.end_text();
        match action {
            Action::Copy => return Asked::Copy,
            Action::Save => return Asked::Save,
            Action::Tool(Tool::Crop) => self.start_crop(),
            Action::Tool(_) => {
                self.hand = false;
                self.mode = Mode::Draw;
                self.editor.command(action);
            }
            Action::Undo | Action::Redo => {
                // a frame or a size being chosen was for what is undone now
                self.mode = Mode::Draw;
                self.editor.command(action);
            }
            other => self.editor.command(other),
        }
        Asked::Nothing
    }

    /// A key in the window that no field took.
    pub(super) fn key(&mut self, key: Key, shift: bool, control: bool, scale: f32) -> Asked {
        if self.editor.panel_key(key) {
            return Asked::Nothing;
        }
        match (key, control) {
            (Key::Char('P'), true) => return self.output(Asked::Pin),
            (Key::Char('T'), true) => return self.output(Asked::Read),
            (Key::Char('G'), false) => {
                self.take_hand();
                return Asked::Nothing;
            }
            (Key::Char('S'), false) => {
                self.start_resize();
                return Asked::Nothing;
            }
            _ => {}
        }
        let step = if shift { BIG_STEP } else { 1 };
        let arrow = match key {
            Key::Left => Some((-1, 0)),
            Key::Right => Some((1, 0)),
            Key::Up => Some((0, -1)),
            Key::Down => Some((0, 1)),
            _ => None,
        };
        if let Mode::Crop(frame) = &mut self.mode {
            match (arrow, key) {
                (Some((x, y)), _) => {
                    frame.nudge(x * step, y * step, control);
                    return Asked::Nothing;
                }
                (None, Key::Enter) => {
                    self.apply_crop();
                    return Asked::Nothing;
                }
                (None, Key::Escape) => {
                    if !frame.cancel() {
                        self.mode = Mode::Draw;
                    }
                    return Asked::Nothing;
                }
                _ => {}
            }
        }
        if matches!(self.mode, Mode::Resize(_)) {
            match key {
                Key::Enter => {
                    self.apply_resize();
                    return Asked::Nothing;
                }
                Key::Escape => {
                    self.mode = Mode::Draw;
                    return Asked::Nothing;
                }
                _ => {}
            }
        }
        if let Some((x, y)) = arrow {
            if self.editor.has_selection() {
                self.editor.nudge(x * step, y * step);
            } else {
                let by = |way: i32| (way as f32 * PAN * scale).round() as i64;
                self.view.scroll_by(by(x), by(y));
            }
            return Asked::Nothing;
        }
        if key == Key::Escape {
            // the drag, the text, the selected shape, then the window
            if self.editor.dragging() {
                self.editor.cancel_drag();
            } else if self.editor.typing() {
                self.editor.end_text();
            } else if !self.editor.deselect() {
                return Asked::Close;
            }
            return Asked::Nothing;
        }
        match keyed(key, control) {
            Some(Keyed::Do(action)) => return self.act(action),
            Some(Keyed::Delete) => self.editor.delete(),
            Some(Keyed::Size { up }) => self.editor.step_size(up),
            None => {}
        }
        Asked::Nothing
    }

    pub(super) fn prefs(&self) -> Prefs {
        self.editor.prefs()
    }
}

#[cfg(test)]
mod tests;
