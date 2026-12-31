//! The shapes: their places, the area they paint, hit testing and dragging.

use std::sync::Arc;

use super::{Annotation, Extent, HideStyle, Metrics, Variant};
use crate::capture::geometry::{Handle, Point, Rect, scale_px};

/// Points kept of one pen path; a longer one is thinned.
pub const MAX_PEN_POINTS: usize = 4096;
/// Characters kept of one text.
pub const MAX_TEXT_CHARS: usize = 2000;
/// Shortest arrow or line, at 100 %; anything less is a click.
const MIN_LINE: u32 = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The head is at `to`.
    Arrow {
        from: Point,
        to: Point,
    },
    Box(Rect),
    Ellipse(Rect),
    Line {
        from: Point,
        to: Point,
    },
    Pen(Arc<[Point]>),
    /// `at` is the top left of the text.
    Text {
        at: Point,
        text: String,
    },
    Highlight(Rect),
    /// `at` is the centre of the badge.
    Number {
        at: Point,
    },
    Hide {
        area: Rect,
        style: HideStyle,
    },
}

/// A place a selected shape can be dragged by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grip {
    Start,
    Bend,
    End,
    Side(Handle),
}

fn shifted(p: Point, dx: i32, dy: i32) -> Point {
    Point {
        x: p.x.saturating_add(dx),
        y: p.y.saturating_add(dy),
    }
}

/// The pixels of all `points`.
fn around(points: &[Point]) -> Rect {
    points
        .iter()
        .fold(Rect::default(), |all, &p| all.union(Rect::spanning(p, p)))
}

impl Shape {
    pub fn translated(&self, dx: i32, dy: i32) -> Self {
        let by = |p| shifted(p, dx, dy);
        match self {
            Self::Arrow { from, to } => Self::Arrow {
                from: by(*from),
                to: by(*to),
            },
            Self::Line { from, to } => Self::Line {
                from: by(*from),
                to: by(*to),
            },
            Self::Ellipse(rect) => Self::Ellipse(rect.translated(dx, dy)),
            Self::Box(rect) => Self::Box(rect.translated(dx, dy)),
            Self::Highlight(rect) => Self::Highlight(rect.translated(dx, dy)),
            Self::Hide { area, style } => Self::Hide {
                area: area.translated(dx, dy),
                style: *style,
            },
            Self::Pen(points) => Self::Pen(points.iter().map(|&p| by(p)).collect()),
            Self::Text { at, text } => Self::Text {
                at: by(*at),
                text: text.clone(),
            },
            Self::Number { at } => Self::Number { at: by(*at) },
        }
    }

    /// The pixels its places cover, without stroke width or text size.
    fn frame(&self) -> Rect {
        match self {
            Self::Arrow { from, to } | Self::Line { from, to } => around(&[*from, *to]),
            Self::Ellipse(rect) | Self::Box(rect) | Self::Highlight(rect) => *rect,
            Self::Hide { area, .. } => *area,
            Self::Pen(points) => around(points),
            Self::Text { at, .. } | Self::Number { at } => Rect::spanning(*at, *at),
        }
    }

    /// The part of a move that keeps the places on `picture`.
    pub(super) fn allowed_move(&self, dx: i32, dy: i32, picture: Rect) -> (i32, i32) {
        let frame = self.frame();
        let moved = frame.translated(dx, dy).clamped_into(picture);
        (
            moved.origin.x - frame.origin.x,
            moved.origin.y - frame.origin.y,
        )
    }

    /// Kept on the picture and within the limits; `None` when too small or empty to keep.
    pub(super) fn normalised(self, picture: Rect, scale: u32) -> Option<Self> {
        let on = |p| picture.nearest(p);
        let long_enough = |a: Point, b: Point| {
            let least = scale_px(MIN_LINE, scale);
            a.x.abs_diff(b.x).max(a.y.abs_diff(b.y)) >= least
        };
        let area = |rect: Rect| {
            rect.intersect(picture)
                .filter(|r| r.width > 1 && r.height > 1)
        };
        Some(match self {
            Self::Arrow { from, to } => {
                let (from, to) = (on(from), on(to));
                long_enough(from, to).then_some(Self::Arrow { from, to })?
            }
            Self::Line { from, to } => {
                let (from, to) = (on(from), on(to));
                long_enough(from, to).then_some(Self::Line { from, to })?
            }
            Self::Box(rect) => Self::Box(area(rect)?),
            Self::Ellipse(rect) => Self::Ellipse(area(rect)?),
            Self::Highlight(rect) => Self::Highlight(area(rect)?),
            Self::Hide { area: rect, style } => Self::Hide {
                area: whole_cell(area(rect)?, style, scale, picture),
                style,
            },
            Self::Pen(points) => Self::Pen(pen(&points, picture)?),
            Self::Text { at, mut text } => {
                if let Some((end, _)) = text.char_indices().nth(MAX_TEXT_CHARS) {
                    text.truncate(end);
                }
                let at = on(at);
                (!text.trim().is_empty()).then_some(Self::Text { at, text })?
            }
            Self::Number { at } => Self::Number { at: on(at) },
        })
    }

    /// Where it can be resized. Pen paths, texts and numbers only move.
    pub fn grips(&self) -> Vec<(Grip, Point)> {
        match self {
            Self::Arrow { from, to } | Self::Line { from, to } => {
                vec![(Grip::Start, *from), (Grip::End, *to)]
            }
            Self::Ellipse(rect)
            | Self::Box(rect)
            | Self::Highlight(rect)
            | Self::Hide { area: rect, .. } => Handle::ALL
                .into_iter()
                .map(|h| (Grip::Side(h), rect.handle_point(h)))
                .collect(),
            Self::Pen(_) | Self::Text { .. } | Self::Number { .. } => Vec::new(),
        }
    }

    /// The shape with `grip` dragged to `to`; unchanged for a grip it does not have.
    pub fn dragged(&self, grip: Grip, to: Point, picture: Rect) -> Self {
        let to_edge = |rect: &Rect, handle| rect.resized(handle, to, picture, 2);
        match (self, grip) {
            (Self::Arrow { to: head, .. }, Grip::Start) => Self::Arrow {
                from: to,
                to: *head,
            },
            (Self::Arrow { from, .. }, Grip::End) => Self::Arrow { from: *from, to },
            (Self::Line { to: end, .. }, Grip::Start) => Self::Line { from: to, to: *end },
            (Self::Line { from, .. }, Grip::End) => Self::Line { from: *from, to },
            (Self::Ellipse(rect), Grip::Side(h)) => Self::Ellipse(to_edge(rect, h)),
            (Self::Box(rect), Grip::Side(h)) => Self::Box(to_edge(rect, h)),
            (Self::Highlight(rect), Grip::Side(h)) => Self::Highlight(to_edge(rect, h)),
            (Self::Hide { area, style }, Grip::Side(h)) => Self::Hide {
                area: to_edge(area, h),
                style: *style,
            },
            _ => self.clone(),
        }
    }
}

/// A pixelated area is at least one cell each way and a blurred one twice its sigma: the mean
/// of a few pixels would say too much about them.
fn whole_cell(area: Rect, style: HideStyle, scale: u32, picture: Rect) -> Rect {
    let cell = match style {
        HideStyle::Solid => return area,
        HideStyle::Blur { sigma } => scale_px(2 * sigma.clamp(8, 28), scale),
        HideStyle::Pixelate { .. } => style.cell_px(scale).unwrap_or_default(),
    };
    Rect {
        width: area.width.max(cell),
        height: area.height.max(cell),
        ..area
    }
    .clamped_into(picture)
}

/// The path without repeated points, thinned to [`MAX_PEN_POINTS`]; `None` for a mere click.
fn pen(points: &[Point], picture: Rect) -> Option<Arc<[Point]>> {
    let mut kept: Vec<Point> = points.iter().map(|&p| picture.nearest(p)).collect();
    kept.dedup();
    while kept.len() > MAX_PEN_POINTS {
        let last = kept[kept.len() - 1];
        let mut index = 0;
        kept.retain(|_| {
            index += 1;
            index % 2 == 1
        });
        kept.push(last);
        kept.dedup();
    }
    (kept.len() > 1).then(|| kept.into())
}

/// Distance from `p` to the segment `a`-`b`.
fn to_segment(p: Point, a: Point, b: Point) -> f64 {
    let point = |q: Point| (f64::from(q.x), f64::from(q.y));
    let ((px, py), (ax, ay), (bx, by)) = (point(p), point(a), point(b));
    let (dx, dy) = (bx - ax, by - ay);
    let length = dx * dx + dy * dy;
    let along = if length > 0.0 {
        (((px - ax) * dx + (py - ay) * dy) / length).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (px - ax - along * dx).hypot(py - ay - along * dy)
}

impl Annotation {
    /// The pixels it can change, a little generously.
    pub fn bounds(&self, scale: u32, extent: &mut Extent<'_>) -> Rect {
        let m = Metrics::new(self.style.width, scale);
        let frame = self.shape.frame();
        // Anti-aliasing reaches one pixel further, rounding another.
        let pad = |half: u32| frame.inflate(half + 2);
        match &self.shape {
            // The bulge of a curve is not always widest at its middle: follow all of it.
            Shape::Arrow { .. } => (1..64)
                .filter_map(|i| self.curve_point(f64::from(i) / 64.))
                .fold(frame, |all, p| all.union(Rect::spanning(p, p)))
                .inflate(m.head_length + m.line * 2),
            Shape::Line { .. } | Shape::Pen(_) => pad(m.line * 3),
            Shape::Box(_) | Shape::Ellipse(_) => pad(m.outline * 3),
            Shape::Highlight(rect) => *rect,
            Shape::Hide { area, .. } => *area,
            Shape::Number { .. } => pad(m.badge_radius + m.badge_ring),
            Shape::Text { at, text } => {
                let (width, height) = extent(text, self.mask_size(m.text_px));
                Rect {
                    origin: *at,
                    width,
                    height,
                }
                .inflate(if self.style.variant == Variant::Plate {
                    m.text_px / 8 + 2
                } else {
                    m.text_px / 8 + 1
                })
            }
        }
    }

    pub(super) fn hits(&self, p: Point, reach: u32, scale: u32, extent: &mut Extent<'_>) -> bool {
        let m = Metrics::new(self.style.width, scale);
        let near = |a, b, width: u32| to_segment(p, a, b) <= f64::from(width / 2 + reach);
        match &self.shape {
            Shape::Ellipse(rect) => {
                let rx = f64::from(rect.width) / 2.;
                let ry = f64::from(rect.height) / 2.;
                let x = f64::from(p.x - rect.origin.x) - rx;
                let y = f64::from(p.y - rect.origin.y) - ry;
                let band = f64::from(reach + m.outline / 2);
                (x / (rx + band)).hypot(y / (ry + band)) <= 1.
                    && (rx <= band || ry <= band || (x / (rx - band)).hypot(y / (ry - band)) >= 1.)
            }
            Shape::Arrow { .. } if self.style.variant == Variant::Curve => (0..64).any(|i| {
                let t = f64::from(i) / 64.;
                self.curve_point(t)
                    .zip(self.curve_point(t + 1. / 64.))
                    .is_some_and(|(a, b)| near(a, b, m.line.max(m.head_half)))
            }),
            Shape::Arrow { from, to } => near(*from, *to, m.line.max(m.head_half)),
            Shape::Line { from, to } => near(*from, *to, m.line),
            Shape::Pen(points) => points.windows(2).any(|s| near(s[0], s[1], m.line)),
            // Only the outline: what is inside a box stays reachable.
            Shape::Box(rect) => {
                let band = m.outline / 2 + reach;
                let inside = rect.width > 2 * band
                    && rect.height > 2 * band
                    && Rect::from_edges(
                        rect.left() + i64::from(band),
                        rect.top() + i64::from(band),
                        rect.right() - i64::from(band),
                        rect.bottom() - i64::from(band),
                    )
                    .contains(p);
                rect.inflate(band).contains(p) && !inside
            }
            Shape::Highlight(rect) => rect.contains(p),
            Shape::Hide { area, .. } => area.contains(p),
            Shape::Number { at } => to_segment(p, *at, *at) <= f64::from(m.badge_radius + reach),
            Shape::Text { .. } => self.bounds(scale, extent).inflate(reach).contains(p),
        }
    }
}

impl Annotation {
    /// Stable through redraw, history and movement. IDs are never reused in a document.
    pub fn sketch_seed(&self) -> u32 {
        (self.id.0 as u32).wrapping_mul(0x9E3779B1)
    }
    pub fn mask_size(&self, px: u32) -> u32 {
        if self.style.variant == Variant::Hand {
            px | (1 << 31)
        } else {
            px
        }
    }
    pub fn curve_point(&self, t: f64) -> Option<Point> {
        let Shape::Arrow { from, to } = self.shape else {
            return None;
        };
        if self.style.variant != Variant::Curve {
            return None;
        }
        let dx = f64::from(to.x - from.x);
        let dy = f64::from(to.y - from.y);
        let f = 4. * t * (1. - t) * f64::from(self.style.bend.clamp(-75, 75)) / 100.;
        Some(Point {
            x: from.x + (t * dx - f * dy).round() as i32,
            y: from.y + (t * dy + f * dx).round() as i32,
        })
    }
    pub fn grips(&self) -> Vec<(Grip, Point)> {
        let mut grips = self.shape.grips();
        if let Some(q) = self.curve_point(0.5) {
            grips.push((Grip::Bend, q));
        }
        grips
    }
    pub fn bend_at(&self, p: Point) -> i16 {
        let Shape::Arrow { from, to } = self.shape else {
            return self.style.bend;
        };
        let dx = f64::from(to.x - from.x);
        let dy = f64::from(to.y - from.y);
        (100. * (dx * f64::from(p.y - from.y) - dy * f64::from(p.x - from.x))
            / (dx * dx + dy * dy).max(1.))
        .round()
        .clamp(-75., 75.) as i16
    }
}
