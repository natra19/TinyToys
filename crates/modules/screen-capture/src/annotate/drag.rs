//! Pointer drags of the editor: drawing a shape, moving it, pulling a grip.

use tt_core::capture::document::{Annotation, Grip, MAX_PEN_POINTS, Shape, ShapeId};
use tt_core::capture::geometry::Handle;
use tt_core::capture::{Point, Rect};
use tt_win::input::Modifiers;

use super::{Editor, REACH, Tool};

#[derive(Debug)]
pub(crate) enum Drag {
    Create {
        start: Point,
        points: Vec<Point>,
        /// What lay under the press, selected by a click without movement.
        under: Option<ShapeId>,
        moved: bool,
    },
    Move {
        id: ShapeId,
        from: Point,
        by: (i32, i32),
    },
    Grip {
        id: ShapeId,
        grip: Grip,
    },
}

impl Editor {
    pub(crate) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// How near counts, in picture pixels.
    fn reach(&self) -> u32 {
        ((f64::from(self.scaled(REACH)) / self.zoom).round() as u32).max(1)
    }

    fn hit(&mut self, p: Point) -> Option<ShapeId> {
        let reach = self.reach();
        let cache = &mut self.cache;
        self.document.hit(p, reach, &mut |text, px| {
            cache.extent(text, px).unwrap_or_default()
        })
    }

    fn grip_at(&self, p: Point) -> Option<(ShapeId, Grip)> {
        let annotation = self.document.get(self.selected?)?;
        let reach = self.reach();
        annotation
            .grips()
            .into_iter()
            .find(|(_, at)| at.x.abs_diff(p.x) <= reach && at.y.abs_diff(p.y) <= reach)
            .map(|(grip, _)| (annotation.id, grip))
    }

    pub(crate) fn pressed(&mut self, at: Point) {
        // A click beside the text box only ends the text.
        if self.typing() {
            self.end_text();
            return;
        }
        let p = self.inside(at);
        if self.panel_press(p) {
            return;
        }
        if let Some((id, grip)) = self.grip_at(p) {
            self.drag = Some(Drag::Grip { id, grip });
            return;
        }
        let under = self.hit(p);
        let tool = self.prefs.tool;
        if under.is_some() && (tool == Tool::Select || under == self.selected) {
            self.selected = under;
            self.drag = under.map(|id| Drag::Move {
                id,
                from: p,
                by: (0, 0),
            });
            return;
        }
        self.selected = None;
        if tool == Tool::Select {
            return;
        }
        self.drag = Some(Drag::Create {
            start: p,
            points: vec![p],
            under,
            moved: false,
        });
        if tool == Tool::Number {
            self.draft = self.draft_of(Shape::Number { at: p });
        }
    }

    pub(crate) fn moved(&mut self, at: Point) {
        let p = self.inside(at);
        let Some(mut drag) = self.drag.take() else {
            self.movable = self.grip_at(p).is_some() || {
                let under = self.hit(p);
                under.is_some() && (self.prefs.tool == Tool::Select || under == self.selected)
            };
            return;
        };
        match &mut drag {
            Drag::Create {
                start,
                points,
                moved,
                ..
            } => {
                *moved |= p != *start;
                if points.last() != Some(&p) && points.len() < MAX_PEN_POINTS * 2 {
                    points.push(p);
                }
                self.draft = self
                    .shape_of(*start, p, points)
                    .and_then(|shape| self.draft_of(shape));
            }
            Drag::Move { id, from, by } => {
                *by = (p.x - from.x, p.y - from.y);
                self.draft = self.moved_draft(*id, *by);
            }
            Drag::Grip { id, grip } => {
                self.draft = self.gripped_draft(*id, *grip, p);
            }
        }
        self.drag = Some(drag);
    }

    /// The shape with `grip` pulled to `p`: Shift keeps circles, angles and bend steps, Alt
    /// keeps the middle where it was.
    fn gripped_draft(&self, id: ShapeId, grip: Grip, p: Point) -> Option<Annotation> {
        let annotation = self.document.get(id)?;
        let picture = self.document.picture();
        let mods = modifiers();
        let mut style = annotation.style;
        if grip == Grip::Bend {
            style.bend = annotation.bend_at(p);
            if mods.shift {
                style.bend = (f32::from(style.bend) / 5.0).round() as i16 * 5;
            }
        }
        let held = mods.shift || mods.alt;
        let shape = match (&annotation.shape, grip) {
            (Shape::Ellipse(rect), Grip::Side(handle)) if held => {
                Shape::Ellipse(resize_ellipse(*rect, handle, p, mods, picture))
            }
            (Shape::Arrow { from, to }, Grip::Start | Grip::End) if held => {
                let anchor = if mods.alt {
                    Point {
                        x: from.x.midpoint(to.x),
                        y: from.y.midpoint(to.y),
                    }
                } else if grip == Grip::Start {
                    *to
                } else {
                    *from
                };
                let (other, moved) = constrain(anchor, p, mods, true);
                if grip == Grip::Start {
                    Shape::Arrow {
                        from: moved,
                        to: other,
                    }
                } else {
                    Shape::Arrow {
                        from: other,
                        to: moved,
                    }
                }
            }
            (shape, _) => shape.dragged(grip, p, picture),
        };
        self.document.draft(Some(id), shape, style)
    }

    fn draft_of(&self, shape: Shape) -> Option<Annotation> {
        self.document.draft(None, shape, self.prefs.style)
    }

    /// The shape the tool draws from `start` to `end`. `None` for tools that draw nothing.
    fn shape_of(&self, start: Point, end: Point, points: &[Point]) -> Option<Shape> {
        let (start, end) = match self.prefs.tool {
            Tool::Box | Tool::Ellipse => constrain(start, end, modifiers(), false),
            Tool::Arrow | Tool::Line => constrain(start, end, modifiers(), true),
            _ => (start, end),
        };
        let area = Rect::spanning(start, end);
        Some(match self.prefs.tool {
            Tool::Arrow => Shape::Arrow {
                from: start,
                to: end,
            },
            Tool::Line => Shape::Line {
                from: start,
                to: end,
            },
            Tool::Box => Shape::Box(area),
            Tool::Ellipse => Shape::Ellipse(area),
            Tool::Highlight => Shape::Highlight(area),
            Tool::Hide => Shape::Hide {
                area,
                style: self.prefs.hide(),
            },
            Tool::Pen => Shape::Pen(points.into()),
            Tool::Number => Shape::Number { at: end },
            Tool::Select | Tool::Text | Tool::Crop => return None,
        })
    }

    fn moved_draft(&mut self, id: ShapeId, (dx, dy): (i32, i32)) -> Option<Annotation> {
        let annotation = self.document.get(id)?.clone();
        let cache = &mut self.cache;
        let bounds = annotation.bounds(self.document.scale(), &mut |text, px| {
            cache.extent(text, px).unwrap_or_default()
        });
        let held = bounds
            .translated(dx, dy)
            .clamped_into(self.document.picture());
        let (dx, dy) = (
            held.origin.x - bounds.origin.x,
            held.origin.y - bounds.origin.y,
        );
        self.document.draft(
            Some(id),
            annotation.shape.translated(dx, dy),
            annotation.style,
        )
    }

    pub(crate) fn released(&mut self, at: Point) {
        self.moved(at);
        let Some(drag) = self.drag.take() else {
            return;
        };
        let draft = self.draft.take();
        let p = self.inside(at);
        match drag {
            Drag::Create {
                start,
                points,
                under,
                moved,
            } => {
                if !moved && under.is_some() && self.prefs.tool != Tool::Text {
                    self.selected = under;
                } else if self.prefs.tool == Tool::Text {
                    self.open_text(start, under);
                } else if self.prefs.tool == Tool::Crop {
                    let area = Rect::spanning(start, p);
                    if area.width > 1 && area.height > 1 {
                        self.document.set_crop(area);
                    }
                } else if let Some(shape) = self.shape_of(start, p, &points) {
                    self.document.add(shape, self.prefs.style);
                }
            }
            Drag::Move { id, by, .. } => {
                if draft.is_some() && by != (0, 0) {
                    self.document.move_by(id, by.0, by.1);
                }
            }
            Drag::Grip { id, grip } => {
                if let Some(draft) = draft {
                    if grip == Grip::Bend {
                        self.document.restyle(id, draft.style);
                    } else {
                        self.document.set_shape(id, draft.shape);
                    }
                }
            }
        }
    }

    pub(crate) fn cancel_drag(&mut self) {
        self.drag = None;
        self.draft = None;
    }

    /// The new selection while the crop tool drags, on the desktop.
    pub(crate) fn cropping(&self) -> Option<Rect> {
        let Some(Drag::Create {
            start,
            points,
            moved: true,
            ..
        }) = &self.drag
        else {
            return None;
        };
        let end = *points.last()?;
        (self.prefs.tool == Tool::Crop)
            .then(|| Rect::spanning(*start, end).translated(self.origin.x, self.origin.y))
    }
}

/// The keys held during a drag; tests never read the real keyboard.
fn modifiers() -> Modifiers {
    #[cfg(test)]
    {
        Modifiers::NONE
    }
    #[cfg(not(test))]
    {
        tt_win::input::held_modifiers()
    }
}

/// The two ends of a drag from `start` to `end`. Shift makes a square, or snaps a line to 45
/// degrees; Alt makes `start` the middle.
fn constrain(start: Point, end: Point, mods: Modifiers, line: bool) -> (Point, Point) {
    let (mut dx, mut dy) = (end.x - start.x, end.y - start.y);
    if mods.shift {
        if line {
            let unit = std::f64::consts::FRAC_PI_4;
            let angle = (f64::from(dy).atan2(f64::from(dx)) / unit).round() * unit;
            let length = f64::from(dx).hypot(f64::from(dy));
            dx = (length * angle.cos()).round() as i32;
            dy = (length * angle.sin()).round() as i32;
        } else {
            let side = dx.abs().max(dy.abs());
            dx = if dx < 0 { -side } else { side };
            dy = if dy < 0 { -side } else { side };
        }
    }
    let first = if mods.alt {
        Point {
            x: start.x - dx,
            y: start.y - dy,
        }
    } else {
        start
    };
    (
        first,
        Point {
            x: start.x + dx,
            y: start.y + dy,
        },
    )
}

fn resize_ellipse(rect: Rect, handle: Handle, p: Point, mods: Modifiers, picture: Rect) -> Rect {
    let centre = Point {
        x: rect.origin.x + (rect.width / 2) as i32,
        y: rect.origin.y + (rect.height / 2) as i32,
    };
    let grip = rect.handle_point(handle);
    if handle.is_corner() {
        let anchor = if mods.alt {
            centre
        } else {
            Point {
                x: (rect.left() + rect.right() - 1) as i32 - grip.x,
                y: (rect.top() + rect.bottom() - 1) as i32 - grip.y,
            }
        };
        let (a, b) = constrain(anchor, p, mods, false);
        return Rect::spanning(a, b).clamped_into(picture);
    }
    let across = matches!(handle, Handle::Left | Handle::Right);
    let mut out = rect.resized(handle, p, picture, 2);
    if mods.alt {
        let free = Modifiers {
            shift: false,
            ..mods
        };
        let (a, b) = constrain(centre, p, free, false);
        let span = Rect::spanning(a, b);
        if across {
            (out.origin.x, out.width) = (span.origin.x, span.width);
        } else {
            (out.origin.y, out.height) = (span.origin.y, span.height);
        }
    }
    if mods.shift {
        if across {
            out.height = out.width;
            out.origin.y = centre.y - (out.height / 2) as i32;
        } else {
            out.width = out.height;
            out.origin.x = centre.x - (out.width / 2) as i32;
        }
    }
    out.clamped_into(picture)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_and_alt_give_a_centred_circle_and_a_level_line() {
        let mods = Modifiers {
            shift: true,
            alt: true,
            ..Modifiers::NONE
        };
        let centre = Point { x: 50, y: 50 };
        let to = Point { x: 80, y: 55 };
        let (a, b) = constrain(centre, to, mods, false);
        assert_eq!(Rect::spanning(a, b), Rect::from_edges(20, 20, 81, 81));
        let (a, b) = constrain(centre, to, mods, true);
        assert_eq!((a.y, a.x + b.x), (b.y, 100));
    }
}
