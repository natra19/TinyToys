//! Geometry is generated in picture space once per paint, before clipping to tiles.
use super::*;
use tiny_skia::StrokeDash;
use tt_core::capture::document::{Edge, Variant};

type Pair = (f32, f32);
fn ribbon(points: &[(Pair, f32)]) -> Option<Path> {
    let mut sides = [Vec::new(), Vec::new()];
    for (i, &((x, y), width)) in points.iter().enumerate() {
        let ((a, b), _) = points[i.saturating_sub(1)];
        let ((c, d), _) = points[(i + 1).min(points.len() - 1)];
        let k = width * 0.5 / (c - a).hypot(d - b).max(0.001);
        for (side, sign) in sides.iter_mut().zip([-1., 1.]) {
            side.push((x + sign * (b - d) * k, y + sign * (c - a) * k));
        }
    }
    let [mut left, right] = sides;
    left.extend(right.into_iter().rev());
    left.push(left[0]);
    polyline(&left)
}

fn sketch(a: Pair, b: Pair, w: f32, mut seed: u32) -> Option<Path> {
    let mut random = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed as f32 / 2147483648. - 1.
    };
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let l = dx.hypot(dy).max(0.001);
    let u = (l * 0.05).min(w * 0.9);
    let v = (l * 0.025).min(0.8 + 0.24 * w);
    let start = -u * (1. + 0.7 * random());
    let end = l + u * (1. + 0.7 * random());
    let (j, k, f) = (random(), random(), random());
    let samples: Vec<_> = (0..=32)
        .map(|i| {
            let t = i as f32 / 32.;
            let m = t * std::f32::consts::PI;
            let x = start + (end - start) * t;
            let y = v * (f * m.sin() + j * (2. * m).sin() + k * 0.45 * (3. * m).sin());
            (
                (a.0 + (x * dx - y * dy) / l, a.1 + (x * dy + y * dx) / l),
                w * (0.94 + 0.15 * (6. * t + 4. * f).sin() - 0.23 * t.powi(6)),
            )
        })
        .collect();
    ribbon(&samples)
}

fn oval(r: Rect, w: f32, seed: u32) -> Option<Path> {
    let f = seed as f32 / 4294967296. * 6.;
    let g = seed.rotate_left(13) as f32 / 4294967296. * 6.;
    let (a, b) = (r.width as f32 / 2., r.height as f32 / 2.);
    let samples: Vec<_> = (0..=104)
        .map(|i| {
            let t = i as f32 / 100.;
            let angle = t * std::f32::consts::TAU + f;
            let d = (a.min(b) * 0.07).min(2.3)
                * ((3. * angle + g).sin() + 0.5 * (5. * angle + f).sin());
            (
                (
                    r.origin.x as f32 + a + (a + d) * angle.cos(),
                    r.origin.y as f32 + b + (b + d) * angle.sin(),
                ),
                w * (0.94 + 0.15 * (6. * t + g).sin()),
            )
        })
        .collect();
    ribbon(&samples)
}

pub(super) fn edge(item: &Item) -> bool {
    let style = item.annotation.style;
    let l = style.colour.luminance();
    let b = Colour::Custom([item.median; 3]).luminance();
    match style.edge {
        Edge::Auto => (l.max(b) + 0.05) / (l.min(b) + 0.05) < 2.5,
        Edge::On => true,
        Edge::Off => false,
    }
}

impl Canvas<'_> {
    pub(super) fn ink(&mut self, item: &Item, m: &Metrics) {
        let a = &item.annotation;
        let v = a.style.variant;
        let mut paths = Vec::new();
        let seed = a.sketch_seed();
        let mut add = |path: Option<Path>, width: u32| {
            let w = width as f32;
            let stroke = Stroke {
                width: w,
                line_cap: if v == Variant::Marker {
                    LineCap::Butt
                } else {
                    LineCap::Round
                },
                line_join: LineJoin::Round,
                dash: if v == Variant::Dashed {
                    StrokeDash::new(vec![4. * w, 2.5 * w], 0.)
                } else {
                    None
                },
                ..Stroke::default()
            };
            paths.push(if width == 0 {
                path
            } else {
                // stroking does not dash by itself
                path.and_then(|p| match &stroke.dash {
                    Some(dash) => p.dash(dash, 1.),
                    None => Some(p),
                })
                .and_then(|p| p.stroke(&stroke, 1.))
            });
        };
        match &a.shape {
            Shape::Box(r) | Shape::Ellipse(r) => {
                let ellipse = matches!(a.shape, Shape::Ellipse(_));
                let (x, y, u, b) = (
                    r.left() as f32,
                    r.top() as f32,
                    r.right() as f32,
                    r.bottom() as f32,
                );
                if v == Variant::Sketch {
                    if ellipse {
                        add(oval(*r, m.outline as f32, seed), 0)
                    } else {
                        for (i, (p, q)) in [
                            ((x, y), (u, y)),
                            ((u, y), (u, b)),
                            ((x, b), (u, b)),
                            ((x, y), (x, b)),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            add(
                                sketch(p, q, m.outline as f32, seed.wrapping_add(i as u32 * 977)),
                                0,
                            )
                        }
                    }
                } else {
                    let path = if ellipse {
                        tiny_skia::Rect::from_ltrb(x, y, u, b).and_then(PathBuilder::from_oval)
                    } else {
                        rounded(
                            *r,
                            if v == Variant::Rounded {
                                (3 * m.outline) as f32
                            } else {
                                0.
                            },
                        )
                    };
                    if v == Variant::Tint {
                        self.alpha = 54;
                        self.fill(path.clone(), a.style.colour.rgb());
                        self.alpha = 255;
                    }
                    add(path, m.outline)
                }
            }
            Shape::Line { from, to } => {
                // An even stroke lies on pixel borders, an odd one on their middles.
                let half = (m.outline % 2) as f32 * 0.5;
                let on = |p: &Point| (p.x as f32 + half, p.y as f32 + half);
                let (p, q) = (on(from), on(to));
                if v == Variant::Sketch {
                    add(sketch(p, q, m.outline as f32, seed), 0)
                } else {
                    add(
                        polyline(&[p, q]),
                        if v == Variant::Marker {
                            3 * m.outline
                        } else {
                            m.outline
                        },
                    )
                }
            }
            Shape::Arrow { from, to } => {
                let (p, q) = (middle(*from), middle(*to));
                let (dx, dy) = (q.0 - p.0, q.1 - p.1);
                let l = dx.hypot(dy);
                let bend = if v == Variant::Curve {
                    f32::from(a.style.bend.clamp(-75, 75)) / 100.
                } else {
                    0.
                };
                let control = (
                    (p.0 + q.0) * 0.5 - 2. * bend * dy,
                    (p.1 + q.1) * 0.5 + 2. * bend * dx,
                );
                let head = (m.head_length as f32).min(l * 0.35);
                let mut tip = |point: Pair| {
                    let x = point.0 - control.0;
                    let y = point.1 - control.1;
                    let k = head / x.hypot(y).max(0.001);
                    let base = (point.0 - k * x, point.1 - k * y);
                    let left = (base.0 - y * k * 0.46, base.1 + x * k * 0.46);
                    let right = (base.0 + y * k * 0.46, base.1 - x * k * 0.46);
                    if v == Variant::Sketch {
                        add(
                            sketch(left, point, m.outline as f32, seed.wrapping_add(977)),
                            0,
                        );
                        add(
                            sketch(right, point, m.outline as f32, seed.wrapping_add(1954)),
                            0,
                        );
                    } else {
                        add(polyline(&[point, left, right, point]), 0)
                    }
                    base
                };
                let end = tip(q);
                let start = if v == Variant::Both { tip(p) } else { p };
                match v {
                    Variant::Sketch => add(sketch(p, q, m.outline as f32, seed), 0),
                    Variant::Taper => add(ribbon(&[(p, 0.5), (end, 2. * m.outline as f32)]), 0),
                    Variant::Curve => {
                        let mut path = PathBuilder::new();
                        path.move_to(p.0, p.1);
                        path.quad_to(control.0, control.1, q.0, q.1);
                        add(path.finish(), m.outline);
                    }
                    _ => add(polyline(&[start, end]), m.outline),
                }
            }
            _ => return,
        }
        if edge(item) && v != Variant::Marker {
            let stroke = Stroke {
                width: 2.,
                line_join: LineJoin::Round,
                ..Stroke::default()
            };
            for path in paths.iter().flatten() {
                self.fill(path.stroke(&stroke, 1.), a.style.colour.on_rgb())
            }
        }
        if v == Variant::Marker {
            self.alpha = 140;
        }
        for path in paths {
            self.fill(path, a.style.colour.rgb());
        }
        self.alpha = 255;
    }
}
