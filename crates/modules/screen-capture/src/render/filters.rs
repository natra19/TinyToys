//! Compute statistics and privacy filters on whole picture rectangles, never on export bands.
use super::RenderError;
use super::pixels::{self, Span};
use tt_core::capture::document::Colour;
use tt_core::capture::{Picture, Point, Rect};

/// The neutral ink that transparency and other hidden areas are flattened onto, blue first.
const INK: [u8; 3] = [24, 20, 17];

pub(super) fn median(base: &Picture, area: Rect, hidden: &[Rect]) -> u8 {
    let mut counts = [0u32; 256];
    let mut n = 0;
    let step = ((u64::from(area.width) * u64::from(area.height) / 4096) as f64)
        .sqrt()
        .ceil()
        .max(1.) as usize;
    for y in (area.top()..area.bottom()).step_by(step) {
        for x in (area.left()..area.right()).step_by(step) {
            if hidden.iter().any(|r| {
                r.contains(Point {
                    x: x as i32,
                    y: y as i32,
                })
            }) {
                continue;
            }
            let at = (y as usize * base.width() as usize + x as usize) * 4;
            let p = &base.bgra()[at..at + 4];
            if p[3] != 0 {
                counts[(213 * p[2] as usize + 715 * p[1] as usize + 72 * p[0] as usize + 500)
                    / 1000] += 1;
                n += 1;
            }
        }
    }
    let mut total = 0;
    counts
        .iter()
        .position(|v| {
            total += v;
            total * 2 >= n
        })
        .unwrap_or(0) as u8
}

pub(super) fn highlight(colour: Colour, median: u8) -> impl FnMut(&mut [u8]) {
    let tint = match colour {
        Colour::Black => Colour::Custom([115, 132, 172]),
        Colour::White => Colour::Custom([171, 223, 255]),
        c => c,
    };
    let [r, g, b] = tint.rgb();
    let t = [b, g, r].map(|v| f32::from(v) / 255.);
    let gain = (0.43 / tint.luminance().sqrt().max(0.01)).min(0.64);
    let m = ((f32::from(median) - 90.) / 80.).clamp(0., 1.);
    move |p| {
        for i in 0..3 {
            let v = f32::from(p[i]);
            p[i] = (v + (1. - m) * gain * (f32::from(p[3]) - v) * t[i] - m * 0.52 * v * (1. - t[i]))
                .round() as u8;
        }
    }
}

/// A blur that keeps only the means of small blocks: the area is averaged into blocks, those are
/// blurred and then stretched back. It reads nothing outside the area or under another hide, and
/// costs about the same at every strength. The rows are shared among the processor's threads.
pub(super) fn blur(
    base: &Picture,
    area: Rect,
    excluded: &[Rect],
    sigma: u32,
) -> Result<Vec<u8>, RenderError> {
    let (w, h) = (area.width as usize, area.height as usize);
    let sigma = sigma.clamp(8, 128) as usize;
    // At least 4, or the small picture of a weak blur is too large to be quick.
    let block = (sigma / 4).max(4);
    let (columns, rows) = (w.div_ceil(block), h.div_ceil(block));
    let mut small = buffer(columns * rows * 3)?;
    let stride = base.width() as usize * 4;
    let first = area.top() as usize * stride + area.left() as usize * 4;
    let hidden: Vec<Span> = excluded.iter().filter_map(|r| Span::of(*r, area)).collect();
    in_bands(&mut small, columns * 3, |top, band| {
        for (j, out) in band.chunks_mut(columns * 3).enumerate() {
            let from = (top + j) * block;
            let to = (from + block).min(h);
            let mut sums = vec![[0u32; 3]; columns];
            for y in from..to {
                let line = &base.bgra()[first + y * stride..][..w * 4];
                for (x, p) in line.as_chunks::<4>().0.iter().enumerate() {
                    let covered = hidden
                        .iter()
                        .any(|s| x.wrapping_sub(s.x) < s.width && y.wrapping_sub(s.y) < s.height);
                    let alpha = if covered { 0 } else { p[3] };
                    let sum = &mut sums[x / block];
                    for c in 0..3 {
                        sum[c] += u32::from(if alpha == 255 {
                            p[c]
                        } else {
                            pixels::mix(p[c], INK[c], alpha)
                        });
                    }
                }
            }
            for (i, (sum, to_pixel)) in sums.iter().zip(out.as_chunks_mut::<3>().0).enumerate() {
                let count = ((w - i * block).min(block) * (to - from)) as u32;
                *to_pixel = sum.map(|v| ((v + count / 2) / count) as u8);
            }
        }
    });
    smooth(&mut small, columns, rows, (sigma / block).max(2))?;
    let mut bytes = buffer(w * h * 4)?;
    // For each column: the two blocks it lies between and the weight of the second, of 256.
    let across = |at: usize, length: usize| {
        let place = ((at * 256 + 128) / block).saturating_sub(128);
        let low = (place / 256).min(length - 1);
        (low, (low + 1).min(length - 1), (place % 256) as u32)
    };
    let columns_of: Vec<_> = (0..w).map(|x| across(x, columns)).collect();
    in_bands(&mut bytes, w * 4, |top, band| {
        for (j, out) in band.chunks_mut(w * 4).enumerate() {
            let (above, below, down) = across(top + j, rows);
            let above = &small[above * columns * 3..][..columns * 3];
            let below = &small[below * columns * 3..][..columns * 3];
            for (&(a, b, right), pixel) in columns_of.iter().zip(out.as_chunks_mut::<4>().0) {
                for c in 0..3 {
                    let upper = u32::from(above[a * 3 + c]) * (256 - right)
                        + u32::from(above[b * 3 + c]) * right;
                    let lower = u32::from(below[a * 3 + c]) * (256 - right)
                        + u32::from(below[b * 3 + c]) * right;
                    pixel[c] = ((upper * (256 - down) + lower * down + 32768) >> 16) as u8;
                }
                pixel[3] = 255;
            }
        }
    });
    Ok(bytes)
}

fn buffer(length: usize) -> Result<Vec<u8>, RenderError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(length)
        .map_err(|_| RenderError::Memory)?;
    bytes.resize(length, 0);
    Ok(bytes)
}

/// `fill` over bands of whole rows of `bytes`, one band a thread, with the row each starts at.
fn in_bands(bytes: &mut [u8], row: usize, fill: impl Fn(usize, &mut [u8]) + Sync) {
    let rows = bytes.len() / row;
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let each = rows.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (i, band) in bytes.chunks_mut(each * row).enumerate() {
            let fill = &fill;
            scope.spawn(move || fill(i * each, band));
        }
    });
}

/// Three sliding box passes per axis approximate a Gaussian, edges clamped.
fn smooth(bytes: &mut [u8], w: usize, h: usize, radius: usize) -> Result<(), RenderError> {
    let mut line: Vec<[u8; 3]> = Vec::new();
    line.try_reserve_exact(w.max(h))
        .map_err(|_| RenderError::Memory)?;
    for (length, lines, step, stride) in [(w, h, 3, w * 3), (h, w, w * 3, 3)] {
        for j in 0..lines {
            let first = j * stride;
            for _ in 0..3 {
                line.clear();
                line.extend((0..length).map(|i| {
                    let k = first + i * step;
                    [bytes[k], bytes[k + 1], bytes[k + 2]]
                }));
                let mut sum = [0i32; 3];
                let taps = (2 * radius + 1) as i32;
                for i in 0..=2 * radius {
                    let p = line[i.saturating_sub(radius).min(length - 1)];
                    for c in 0..3 {
                        sum[c] += i32::from(p[c]);
                    }
                }
                for i in 0..length {
                    let left = line[i.saturating_sub(radius)];
                    let right = line[(i + radius + 1).min(length - 1)];
                    for c in 0..3 {
                        bytes[first + i * step + c] = ((sum[c] + taps / 2) / taps) as u8;
                        sum[c] += i32::from(right[c]) - i32::from(left[c]);
                    }
                }
            }
        }
    }
    Ok(())
}
