//! Antialiased per-pixel RGBA renderer for Traces graphs (line and bars).
//!
//! Draws directly into a [`SharedPixelBuffer<Rgba8Pixel>`] (premultiplied alpha) so graphs
//! composite cleanly over Panel, Faint and None backgrounds without Slint `Path` edge artefacts.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use tt_core::settings::OverlayGraphStyle;

use super::history::SamplePoint;

/// Default Traces plot size in logical pixels.
pub const TRACE_WIDTH: u32 = 128;
pub const TRACE_HEIGHT: u32 = 24;

const OUTLINE_RGB: [u8; 3] = [0x08, 0x0C, 0x13];
const WHITE_RGB: [u8; 3] = [0xFF, 0xFF, 0xFF];
const INSET: f32 = 4.0;

/// A straight piece of a stroke, from one point to another, in physical pixels.
type Segment = ((f32, f32), (f32, f32));

/// What to paint into one Traces plot image.
#[derive(Clone, Copy, Debug)]
pub struct PlotSpec<'a> {
    pub points: &'a [SamplePoint],
    pub ceiling: f32,
    pub style: OverlayGraphStyle,
    pub color: [u8; 3],
    /// True on Faint and None: paints a dark `#080C13` contour under strokes and bars.
    pub outlined: bool,
    /// True on Panel: paints a quiet 1 px baseline rule at `height - 3`.
    pub baseline: bool,
    pub high_contrast: bool,
    pub hc_text: [u8; 3],
    pub logical_width: u32,
    pub logical_height: u32,
    pub scale: f32,
}

/// Renders one graph into a premultiplied RGBA Slint [`Image`].
pub fn render_image(spec: PlotSpec<'_>) -> Image {
    Image::from_rgba8_premultiplied(render(spec))
}

/// Renders one graph into a premultiplied RGBA pixel buffer at physical pixels.
pub fn render(spec: PlotSpec<'_>) -> SharedPixelBuffer<Rgba8Pixel> {
    let scale = spec.scale.max(1.0);
    let width = ((spec.logical_width as f32) * scale).round().max(1.0) as u32;
    let height = ((spec.logical_height as f32) * scale).round().max(1.0) as u32;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    let mut canvas = Canvas {
        pixels: buffer.make_mut_slice(),
        width: width as usize,
        height: height as usize,
        scale,
    };

    if spec.baseline {
        let y = (height as f32 - 3.0 * scale).round();
        let (rgb, alpha) = if spec.high_contrast {
            (spec.hc_text, 0.45)
        } else {
            (WHITE_RGB, 0x24 as f32 / 255.0)
        };
        let pad = (INSET * scale).round();
        canvas.fill_rect(
            pad,
            y,
            (width as f32 - 2.0 * pad).max(0.0),
            scale.round().max(1.0),
            rgb,
            alpha,
        );
    }

    match spec.style {
        OverlayGraphStyle::Line => draw_lines(&mut canvas, spec),
        OverlayGraphStyle::Bars => draw_bars(&mut canvas, spec),
    }

    buffer
}

struct Canvas<'a> {
    pixels: &'a mut [Rgba8Pixel],
    width: usize,
    height: usize,
    scale: f32,
}

impl Canvas<'_> {
    fn blend_pixel(&mut self, x: usize, y: usize, rgb: [u8; 3], alpha: f32) {
        if x >= self.width || y >= self.height || alpha <= 0.0 {
            return;
        }
        let a = alpha.clamp(0.0, 1.0);
        let dst = &mut self.pixels[y * self.width + x];
        let inv = 1.0 - a;
        let sr = f32::from(rgb[0]) * a;
        let sg = f32::from(rgb[1]) * a;
        let sb = f32::from(rgb[2]) * a;
        let sa = 255.0 * a;
        dst.r = (sr + f32::from(dst.r) * inv).round().clamp(0.0, 255.0) as u8;
        dst.g = (sg + f32::from(dst.g) * inv).round().clamp(0.0, 255.0) as u8;
        dst.b = (sb + f32::from(dst.b) * inv).round().clamp(0.0, 255.0) as u8;
        dst.a = (sa + f32::from(dst.a) * inv).round().clamp(0.0, 255.0) as u8;
    }

    fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], alpha: f32) {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let x0 = x.floor().max(0.0) as usize;
        let y0 = y.floor().max(0.0) as usize;
        let x1 = (x + w).ceil().min(self.width as f32).max(0.0) as usize;
        let y1 = (y + h).ceil().min(self.height as f32).max(0.0) as usize;
        for py in y0..y1 {
            let cy = ((py as f32 + 1.0).min(y + h) - (py as f32).max(y)).clamp(0.0, 1.0);
            for px in x0..x1 {
                let cx = ((px as f32 + 1.0).min(x + w) - (px as f32).max(x)).clamp(0.0, 1.0);
                self.blend_pixel(px, py, rgb, alpha * cx * cy);
            }
        }
    }

    fn stroke_segments(&mut self, segments: &[Segment], radius: f32, rgb: [u8; 3]) {
        if segments.is_empty() {
            return;
        }
        let mut mask = vec![0.0_f32; self.width * self.height];
        let reach = radius + 1.0;
        for &((x0, y0), (x1, y1)) in segments {
            let (dx, dy) = (x1 - x0, y1 - y0);
            let len_sq = dx * dx + dy * dy;
            let c0 = (x0.min(x1) - reach).max(0.0) as usize;
            let c1 = ((x0.max(x1) + reach).ceil().max(0.0) as usize).min(self.width);
            let r0 = (y0.min(y1) - reach).max(0.0) as usize;
            let r1 = ((y0.max(y1) + reach).ceil().max(0.0) as usize).min(self.height);
            for y in r0..r1 {
                for x in c0..c1 {
                    let (ax, ay) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                    let dist = if len_sq < 1e-6 {
                        (ax * ax + ay * ay).sqrt()
                    } else {
                        let t = ((ax * dx + ay * dy) / len_sq).clamp(0.0, 1.0);
                        ((ax - t * dx).powi(2) + (ay - t * dy).powi(2)).sqrt()
                    };
                    let cover = (radius + 0.5 - dist).clamp(0.0, 1.0);
                    let slot = &mut mask[y * self.width + x];
                    *slot = slot.max(cover);
                }
            }
        }
        for y in 0..self.height {
            for x in 0..self.width {
                let cover = mask[y * self.width + x];
                if cover > 0.0 {
                    self.blend_pixel(x, y, rgb, cover);
                }
            }
        }
    }

    fn draw_hollow_triangle(&mut self, cx: f32, cy: f32, rgb: [u8; 3], outlined: bool) {
        let half_w = 3.0 * self.scale;
        let height = 5.0 * self.scale;
        let top = (cx, (cy - height * 0.6).max(1.5 * self.scale));
        let left = (cx - half_w, top.1 + height);
        let right = (cx + half_w, top.1 + height);
        let edges = [(top, left), (left, right), (right, top)];
        if outlined {
            self.stroke_segments(&edges, 1.7 * self.scale, OUTLINE_RGB);
        }
        self.stroke_segments(&edges, 0.7 * self.scale, rgb);
    }
}

fn coord_x(index: usize, count: usize, width: f32, scale: f32) -> f32 {
    let pad = INSET * scale;
    let span = (width - 2.0 * pad).max(1.0);
    if count <= 1 {
        pad + span
    } else {
        pad + (index as f32) * span / ((count - 1) as f32)
    }
}

fn coord_y(value: f32, ceiling: f32, height: f32, scale: f32) -> f32 {
    let pad = INSET * scale;
    let span = (height - 2.0 * pad).max(1.0);
    let norm = (value / ceiling.max(1e-6)).clamp(0.0, 1.0);
    height - pad - norm * span
}

fn draw_lines(canvas: &mut Canvas<'_>, spec: PlotSpec<'_>) {
    let count = spec.points.len();
    if count == 0 {
        return;
    }
    let width = canvas.width as f32;
    let height = canvas.height as f32;
    let scale = canvas.scale;
    let line_r = 0.9 * scale;
    let outline_r = (1.8 + 2.5) * 0.5 * scale;
    let dot_r = 2.2 * scale;
    let dot_outline_r = dot_r + 1.25 * scale;

    let mut primary_runs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut secondary_runs: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut slow_marks: Vec<(f32, f32)> = Vec::new();
    let mut cap_ticks: Vec<Segment> = Vec::new();
    let mut cur_primary: Vec<(f32, f32)> = Vec::new();
    let mut cur_secondary: Vec<(f32, f32)> = Vec::new();

    for (idx, point) in spec.points.iter().enumerate() {
        let x = coord_x(idx, count, width, scale);
        match *point {
            SamplePoint::Missing => {
                if !cur_primary.is_empty() {
                    primary_runs.push(std::mem::take(&mut cur_primary));
                }
                if !cur_secondary.is_empty() {
                    secondary_runs.push(std::mem::take(&mut cur_secondary));
                }
            }
            SamplePoint::Scalar { value, slow } => {
                let y = coord_y(value, spec.ceiling, height, scale);
                cur_primary.push((x, y));
                if slow {
                    slow_marks.push((x, y));
                }
                if value > spec.ceiling {
                    let half = 2.0 * scale;
                    cap_ticks.push(((x - half, y), (x + half, y)));
                }
            }
            SamplePoint::Dual { primary, secondary } => {
                let y1 = coord_y(primary, spec.ceiling, height, scale);
                let y2 = coord_y(secondary, spec.ceiling, height, scale);
                cur_primary.push((x, y1));
                cur_secondary.push((x, y2));
                if primary > spec.ceiling {
                    let half = 2.0 * scale;
                    cap_ticks.push(((x - half, y1), (x + half, y1)));
                }
            }
        }
    }
    if !cur_primary.is_empty() {
        primary_runs.push(cur_primary);
    }
    if !cur_secondary.is_empty() {
        secondary_runs.push(cur_secondary);
    }

    let primary_segments = runs_to_segments(&primary_runs);
    let dashed_secondary = dash_runs(&secondary_runs, 3.0 * scale, 3.0 * scale);
    let newest = primary_runs.last().and_then(|run| run.last().copied());

    if spec.outlined {
        canvas.stroke_segments(&primary_segments, outline_r, OUTLINE_RGB);
        canvas.stroke_segments(&dashed_secondary, outline_r * 0.85, OUTLINE_RGB);
        canvas.stroke_segments(&cap_ticks, outline_r * 0.85, OUTLINE_RGB);
        if let Some(pt) = newest {
            canvas.stroke_segments(&[(pt, pt)], dot_outline_r, OUTLINE_RGB);
        }
    }

    canvas.stroke_segments(&primary_segments, line_r, spec.color);
    canvas.stroke_segments(&dashed_secondary, line_r * 0.85, WHITE_RGB);
    canvas.stroke_segments(&cap_ticks, line_r, spec.color);
    if let Some(pt) = newest {
        canvas.stroke_segments(&[(pt, pt)], dot_r, spec.color);
    }
    for (x, y) in slow_marks {
        canvas.draw_hollow_triangle(x, y, spec.color, spec.outlined);
    }
}

fn runs_to_segments(runs: &[Vec<(f32, f32)>]) -> Vec<Segment> {
    let mut out = Vec::new();
    for run in runs {
        match run.as_slice() {
            [] => {}
            [only] => out.push((*only, *only)),
            many => out.extend(many.windows(2).map(|pair| (pair[0], pair[1]))),
        }
    }
    out
}

/// Splits continuous polylines into `on` / `off` dashes along arc length.
fn dash_runs(runs: &[Vec<(f32, f32)>], on: f32, off: f32) -> Vec<Segment> {
    let period = (on + off).max(1.0);
    let mut out = Vec::new();
    for run in runs {
        let mut phase = 0.0_f32;
        for pair in run.windows(2) {
            let (p0, p1) = (pair[0], pair[1]);
            let (dx, dy) = (p1.0 - p0.0, p1.1 - p0.1);
            let len = (dx * dx + dy * dy).sqrt();
            if len < 1e-4 {
                continue;
            }
            let mut walked = 0.0_f32;
            while walked < len {
                let in_period = phase % period;
                if in_period < on {
                    let step = (on - in_period).min(len - walked);
                    let t0 = walked / len;
                    let t1 = (walked + step) / len;
                    out.push((
                        (p0.0 + dx * t0, p0.1 + dy * t0),
                        (p0.0 + dx * t1, p0.1 + dy * t1),
                    ));
                    walked += step;
                    phase += step;
                } else {
                    let step = (period - in_period).min(len - walked);
                    walked += step;
                    phase += step;
                }
            }
        }
    }
    out
}

fn draw_bars(canvas: &mut Canvas<'_>, spec: PlotSpec<'_>) {
    let count = spec.points.len();
    if count == 0 {
        return;
    }
    let scale = canvas.scale;
    let pad = INSET * scale;
    let span_w = (canvas.width as f32 - 2.0 * pad).max(1.0);
    let span_h = (canvas.height as f32 - 2.0 * pad).max(1.0);
    let max_bars = (((spec.logical_width as f32) - 2.0 * INSET) / 3.0)
        .floor()
        .max(1.0) as usize;
    let bars = count.min(max_bars);
    let pitch = span_w / (bars as f32);
    let bar_w = (pitch * 0.53).max(scale).round();
    let baseline = canvas.height as f32 - pad;

    let mut slow_marks: Vec<(f32, f32)> = Vec::new();
    for bucket in 0..bars {
        let start = bucket * count / bars;
        let end = ((bucket + 1) * count / bars).max(start + 1).min(count);
        let slice = &spec.points[start..end];
        if slice.is_empty() || slice.iter().any(|p| matches!(p, SamplePoint::Missing)) {
            continue;
        }
        let mut peak = 0.0_f32;
        let mut secondary: Option<f32> = None;
        let mut slow = false;
        for point in slice {
            match *point {
                SamplePoint::Scalar { value, slow: s } => {
                    peak = peak.max(value);
                    slow |= s;
                }
                SamplePoint::Dual {
                    primary,
                    secondary: up,
                } => {
                    peak = peak.max(primary);
                    secondary = Some(secondary.map_or(up, |cur| cur.max(up)));
                }
                SamplePoint::Missing => {}
            }
        }
        let norm = (peak / spec.ceiling.max(1e-6)).clamp(0.0, 1.0);
        let bar_h = (norm * span_h).max(scale.round().max(1.0));
        let x = (pad + bucket as f32 * pitch + (pitch - bar_w) * 0.5).round();
        let y = (baseline - bar_h).round();
        if spec.outlined {
            let border = scale.round().max(1.0);
            canvas.fill_rect(
                x - border,
                y - border,
                bar_w + 2.0 * border,
                bar_h + 2.0 * border,
                OUTLINE_RGB,
                1.0,
            );
        }
        canvas.fill_rect(x, y, bar_w, bar_h, spec.color, 1.0);
        if let Some(up) = secondary {
            let up_norm = (up / spec.ceiling.max(1e-6)).clamp(0.0, 1.0);
            let tick_h = (1.5 * scale).round().max(1.0);
            let tick_y = (baseline - up_norm * span_h - tick_h * 0.5).clamp(pad, baseline - tick_h);
            canvas.fill_rect(x, tick_y, bar_w, tick_h, WHITE_RGB, 1.0);
        }
        if slow {
            slow_marks.push((x + bar_w * 0.5, y));
        }
    }
    for (x, y) in slow_marks {
        canvas.draw_hollow_triangle(x, y, spec.color, spec.outlined);
    }
}

#[cfg(test)]
mod tests;
