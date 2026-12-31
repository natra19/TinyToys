//! The plots and the mark lane of the History view: one column per physical pixel, the area
//! the average and the line the highest. A column without a value draws nothing.

use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

use super::{MOST, Segment, inset, mix, stroke};

/// What one plot shows, one entry per column: fractions of the axis from 0 to 1.
pub(crate) struct Trace<'a> {
    pub(crate) average: &'a [Option<f32>],
    pub(crate) highest: &'a [Option<f32>],
    /// A second line, dashed and without an area (network send).
    pub(crate) dashed: Option<&'a [Option<f32>]>,
}

#[derive(Clone, Copy)]
pub(crate) struct Style {
    pub(crate) background: Rgb8Pixel,
    /// Behind the columns that have a record; a gap keeps the background.
    pub(crate) ground: Rgb8Pixel,
    /// The colour around the plot, shown in its rounded corners.
    pub(crate) around: Rgb8Pixel,
    pub(crate) area: Rgb8Pixel,
    pub(crate) line: Rgb8Pixel,
    pub(crate) ink: Rgb8Pixel,
}

/// The vertical pixel of a fraction of the axis.
pub(crate) fn level_y(fraction: f32, height: u32, scale: f32) -> f32 {
    let edge = inset(scale);
    edge + (1.0 - fraction.clamp(0.0, 1.0)) * (height as f32 - 2.0 * edge)
}

fn segments(values: &[Option<f32>], height: u32, scale: f32) -> Vec<Segment> {
    let at = |column: usize| {
        let value = values.get(column).copied().flatten()?;
        Some((column as f32 + 0.5, level_y(value, height, scale)))
    };
    let mut segments = Vec::new();
    for column in 0..values.len() {
        let Some(here) = at(column) else {
            continue;
        };
        match at(column + 1) {
            Some(next) => segments.push((here, next)),
            // a column on its own is as wide as it is
            None if column.checked_sub(1).and_then(at).is_none() => {
                segments.push(((here.0 - 0.5, here.1), (here.0 + 0.5, here.1)));
            }
            None => {}
        }
    }
    segments
}

/// The radius of the plot's corners, logical.
const CORNER: f32 = 4.0;

fn round_corners(pixels: &mut [Rgb8Pixel], width: usize, around: Rgb8Pixel, radius: f32) {
    let height = pixels.len() / width;
    let side = (radius.ceil() as usize).min(width / 2).min(height / 2);
    for y in 0..side {
        for x in 0..side {
            let away =
                ((radius - x as f32 - 0.5).powi(2) + (radius - y as f32 - 0.5).powi(2)).sqrt();
            let cover = (away - radius + 0.5).clamp(0.0, 1.0);
            if cover > 0.0 {
                for (x, y) in [
                    (x, y),
                    (width - 1 - x, y),
                    (x, height - 1 - y),
                    (width - 1 - x, height - 1 - y),
                ] {
                    mix(&mut pixels[y * width + x], around, cover);
                }
            }
        }
    }
}

/// `None` while the plot has no size. `width` is the number of columns.
pub(crate) fn plot(
    trace: &Trace<'_>,
    width: u32,
    height: u32,
    scale: f32,
    style: Style,
) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    if width == 0 || height == 0 || width > MOST || height > MOST {
        return None;
    }
    let wide = width as usize;
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(width, height);
    let pixels = buffer.make_mut_slice();
    pixels.fill(style.background);
    for (x, value) in trace.average.iter().enumerate().take(wide) {
        let Some(value) = *value else {
            continue;
        };
        let top = level_y(value, height, scale);
        for y in 0..height as usize {
            pixels[y * wide + x] = style.ground;
            let cover = (y as f32 + 1.0 - top).clamp(0.0, 1.0);
            if cover > 0.0 {
                mix(&mut pixels[y * wide + x], style.area, cover);
            }
        }
    }
    // 1.6 px, logical
    stroke(
        pixels,
        wide,
        &segments(trace.highest, height, scale),
        0.8 * scale,
        style.line,
    );
    if let Some(dashed) = trace.dashed {
        let mut over = pixels.to_vec();
        stroke(
            &mut over,
            wide,
            &segments(dashed, height, scale),
            0.625 * scale,
            style.ink,
        );
        // 5 px on, 3 px off
        for (at, (pixel, with)) in pixels.iter_mut().zip(over).enumerate() {
            if ((at % wide) as f32 / scale) % 8.0 < 5.0 {
                *pixel = with;
            }
        }
    }
    round_corners(pixels, wide, style.around, CORNER * scale);
    Some(buffer)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Shape {
    /// High CPU.
    Triangle,
    /// High memory.
    Diamond,
}

/// Whether the point, from -1 to 1 on both axes with y downwards, is inside the shape.
fn inside(shape: Shape, x: f32, y: f32) -> bool {
    match shape {
        Shape::Triangle => x.abs() <= (y + 1.0) / 2.0 && y <= 1.0,
        Shape::Diamond => x.abs() + y.abs() <= 1.0,
    }
}

/// Marks of `height` pixels a side on nothing, centred on the given columns.
pub(crate) fn marks(
    at: &[(f32, Shape)],
    width: u32,
    height: u32,
    ink: Rgb8Pixel,
) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    const SAMPLES: u32 = 4;
    if width == 0 || height == 0 || width > MOST || height > MOST {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let pixels = buffer.make_mut_slice();
    pixels.fill(Rgba8Pixel::default());
    let half = height as f32 / 2.0;
    for &(centre, shape) in at {
        // never cut at either end
        let centre = centre.clamp(half, (width as f32 - half).max(half));
        let from = (centre - half).floor().max(0.0) as u32;
        let to = ((centre + half).ceil() as u32).min(width);
        for y in 0..height {
            for x in from..to {
                let mut covered = 0;
                for sy in 0..SAMPLES {
                    for sx in 0..SAMPLES {
                        let px = x as f32 + (sx as f32 + 0.5) / SAMPLES as f32;
                        let py = y as f32 + (sy as f32 + 0.5) / SAMPLES as f32;
                        if inside(shape, (px - centre) / half, (py - half) / half) {
                            covered += 1;
                        }
                    }
                }
                if covered > 0 {
                    let alpha = (covered * 255 / (SAMPLES * SAMPLES)) as u8;
                    let pixel = &mut pixels[(y * width + x) as usize];
                    *pixel = Rgba8Pixel {
                        r: ink.r,
                        g: ink.g,
                        b: ink.b,
                        a: alpha.max(pixel.a),
                    };
                }
            }
        }
    }
    Some(buffer)
}

#[cfg(test)]
mod tests;
