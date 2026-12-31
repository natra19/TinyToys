//! Draws one series into an opaque image at physical pixels: flat area, gridlines at the quarters,
//! an antialiased line and, on a main graph, a dot at the newest sample. `Path` is not used: partial repaints of it blend edges twice.

use slint::{Rgb8Pixel, Rgba8Pixel, SharedPixelBuffer};

pub(crate) mod timeline;

/// The colours of one graph. All opaque.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Palette {
    pub(crate) background: Rgb8Pixel,
    pub(crate) area: Rgb8Pixel,
    pub(crate) grid: Rgb8Pixel,
    pub(crate) line: Rgb8Pixel,
}

/// One run of connected points: `x` from 0 (oldest) to 1 (now), `y` from 0 (bottom) to 1 (top).
/// Values outside are clipped. A gap is the space between two runs.
pub(crate) type Run = Vec<(f32, f32)>;

/// What to draw, in physical pixels.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Plot<'a> {
    pub(crate) runs: &'a [Run],
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) scale: f32,
    /// Whether the quarter gridlines are drawn (not in sparklines).
    pub(crate) grid: bool,
    /// The line of a small plot: 1.5 px instead of 2.
    pub(crate) thin: bool,
    /// Physical pixels at the right that the data does not reach.
    pub(crate) right: f32,
    /// The outline of the dot at the newest sample; `None` for no dot.
    pub(crate) dot: Option<Rgb8Pixel>,
}

/// The largest side drawn; a layout never asks for more.
const MOST: u32 = 8192;

type Segment = ((f32, f32), (f32, f32));

/// The vertical room left above and below, so that a line at 0 or the top is not cut.
pub(crate) fn inset(scale: f32) -> f32 {
    scale.max(1.0)
}

/// The dot at the newest sample: its own radius, and with the outline around it, logical.
const DOT: f32 = 3.5;
const OUTLINE: f32 = 5.5;

/// The room above and below the values of a plot, which the dot needs more of.
pub(crate) fn edge(scale: f32, dot: bool) -> f32 {
    if dot { OUTLINE * scale } else { inset(scale) }
}

/// The pixel row of a value from 0 to 1.
fn level(value: f32, height: f32, edge: f32) -> f32 {
    edge + (1.0 - value.clamp(0.0, 1.0)) * (height - 2.0 * edge)
}

fn segments(plot: Plot<'_>, width: f32, height: f32) -> Vec<Segment> {
    let edge = edge(plot.scale, plot.dot.is_some());
    let mut segments = Vec::new();
    for run in plot.runs {
        let points: Vec<(f32, f32)> = run
            .iter()
            .map(|&(x, value)| (x * (width - plot.right), level(value, height, edge)))
            .collect();
        match points.as_slice() {
            // a lone sample is a dot
            [only] => segments.push((*only, *only)),
            many => segments.extend(many.windows(2).map(|pair| (pair[0], pair[1]))),
        }
    }
    segments
}

fn mix(pixel: &mut Rgb8Pixel, over: Rgb8Pixel, amount: f32) {
    let channel = |under: u8, over: u8| {
        (f32::from(under) + (f32::from(over) - f32::from(under)) * amount).round() as u8
    };
    *pixel = Rgb8Pixel {
        r: channel(pixel.r, over.r),
        g: channel(pixel.g, over.g),
        b: channel(pixel.b, over.b),
    };
}

fn fill_area(pixels: &mut [Rgb8Pixel], width: usize, segments: &[Segment], color: Rgb8Pixel) {
    let height = pixels.len() / width;
    // the line's height in each column, `height` where there is none
    let mut top = vec![height as f32; width];
    for &((x0, y0), (x1, y1)) in segments {
        let from = (x0 - 0.5).ceil().max(0.0) as usize;
        let to = ((x1 - 0.5).ceil().max(0.0) as usize).min(width);
        for (x, top) in top.iter_mut().enumerate().take(to).skip(from) {
            let along = (x as f32 + 0.5 - x0) / (x1 - x0).max(1e-3);
            *top = (y0 + (y1 - y0) * along).max(0.0);
        }
    }
    for (y, row) in pixels.chunks_exact_mut(width).enumerate() {
        for (pixel, top) in row.iter_mut().zip(&top) {
            let cover = (y as f32 + 1.0 - top).clamp(0.0, 1.0);
            if cover > 0.0 {
                mix(pixel, color, cover);
            }
        }
    }
}

fn stroke(pixels: &mut [Rgb8Pixel], width: usize, segments: &[Segment], half: f32, ink: Rgb8Pixel) {
    let height = pixels.len() / width;
    // the greatest coverage of each pixel, so that joints are blended once
    let mut mask = vec![0.0_f32; pixels.len()];
    for &((x0, y0), (x1, y1)) in segments {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let length = (dx * dx + dy * dy).max(1e-6);
        let reach = half + 1.0;
        let columns =
            (x0.min(x1) - reach).max(0.0) as usize..((x0.max(x1) + reach).max(0.0) as usize + 1);
        let rows =
            (y0.min(y1) - reach).max(0.0) as usize..((y0.max(y1) + reach).max(0.0) as usize + 1);
        for y in rows.start..rows.end.min(height) {
            for x in columns.start..columns.end.min(width) {
                let (ax, ay) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let near = ((ax * dx + ay * dy) / length).clamp(0.0, 1.0);
                let distance = ((ax - near * dx).powi(2) + (ay - near * dy).powi(2)).sqrt();
                let cover = (half + 0.5 - distance).clamp(0.0, 1.0);
                let at = &mut mask[y * width + x];
                *at = at.max(cover);
            }
        }
    }
    for (pixel, cover) in pixels.iter_mut().zip(mask) {
        if cover > 0.0 {
            mix(pixel, ink, cover);
        }
    }
}

fn thickness(plot: Plot<'_>) -> usize {
    (plot.scale.round().max(1.0) as usize)
        .min(plot.height as usize)
        .min(plot.width as usize)
}

/// The first pixel row of the gridline at `quarter` quarters of the values.
fn quarter_row(plot: Plot<'_>, quarter: u8) -> usize {
    let edge = edge(plot.scale, plot.dot.is_some());
    let at = level(f32::from(quarter) / 4.0, plot.height as f32, edge);
    (at.round() as usize).min(plot.height as usize - thickness(plot))
}

/// Three lines across at the quarters of the values with the baseline, and three down at the
/// quarters of the time, each one logical pixel on whole physical pixels.
fn gridlines(pixels: &mut [Rgb8Pixel], plot: Plot<'_>, color: Rgb8Pixel) {
    let width = plot.width as usize;
    let thick = thickness(plot);
    let top = quarter_row(plot, 4);
    let bottom = quarter_row(plot, 0) + thick;
    for quarter in 0..4 {
        let y = quarter_row(plot, quarter);
        pixels[y * width..(y + thick) * width].fill(color);
    }
    let span = (plot.width as f32 - plot.right).max(0.0);
    for quarter in 1..4 {
        let x = ((span * f32::from(quarter as u8) / 4.0).round() as usize).min(width - thick);
        for y in top..bottom {
            pixels[y * width + x..y * width + x + thick].fill(color);
        }
    }
}

fn disc(pixels: &mut [Rgb8Pixel], width: usize, at: (f32, f32), radius: f32, ink: Rgb8Pixel) {
    stroke(pixels, width, &[(at, at)], radius, ink);
}

/// `None` while the element has no size yet.
pub(crate) fn draw(plot: Plot<'_>, palette: Palette) -> Option<SharedPixelBuffer<Rgb8Pixel>> {
    if plot.width == 0 || plot.height == 0 || plot.width > MOST || plot.height > MOST {
        return None;
    }
    let width = plot.width as usize;
    let mut buffer = SharedPixelBuffer::<Rgb8Pixel>::new(plot.width, plot.height);
    let pixels = buffer.make_mut_slice();
    pixels.fill(palette.background);
    let segments = segments(plot, plot.width as f32, plot.height as f32);
    // with gridlines the area stands on the line at 0, not below it
    let floor = if plot.grid {
        quarter_row(plot, 0) + thickness(plot)
    } else {
        plot.height as usize
    };
    fill_area(&mut pixels[..floor * width], width, &segments, palette.area);
    if plot.grid {
        gridlines(pixels, plot, palette.grid);
    }
    // 2 px in graphs, 1.5 px in small plots, both logical
    let half = plot.scale * if plot.thin { 0.75 } else { 1.0 };
    stroke(pixels, width, &segments, half, palette.line);
    // the newest sample is the last point of the last run
    if let (Some(ring), Some(&(_, newest))) = (plot.dot, segments.last()) {
        disc(pixels, width, newest, OUTLINE * plot.scale, ring);
        disc(pixels, width, newest, DOT * plot.scale, palette.line);
    }
    Some(buffer)
}

/// `drawn` with its pixels of the `background` colour made transparent.
pub(crate) fn cut_out(
    drawn: &SharedPixelBuffer<Rgb8Pixel>,
    background: Rgb8Pixel,
) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut cut = SharedPixelBuffer::<Rgba8Pixel>::new(drawn.width(), drawn.height());
    for (to, &from) in cut.make_mut_slice().iter_mut().zip(drawn.as_slice()) {
        if from != background {
            *to = Rgba8Pixel {
                r: from.r,
                g: from.g,
                b: from.b,
                a: 255,
            };
        }
    }
    cut
}

#[cfg(test)]
mod tests;
