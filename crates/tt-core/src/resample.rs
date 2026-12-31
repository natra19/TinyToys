//! Premultiplied Lanczos-3 resampling for straight-alpha RGBA icons.
//!
//! Pure logic, safe Rust, runs off the UI thread so icons are drawn 1:1 by Slint's
//! software renderer without nearest-neighbor scaling.

#[cfg(test)]
mod tests;

const LANCZOS_A: f64 = 3.0;

struct Taps {
    first: usize,
    weights: Vec<f32>,
}

fn lanczos(x: f64) -> f64 {
    let ax = x.abs();
    if ax < 1e-9 {
        1.0
    } else if ax >= LANCZOS_A {
        0.0
    } else {
        let px = std::f64::consts::PI * ax;
        let pxa = px / LANCZOS_A;
        (px.sin() / px) * (pxa.sin() / pxa)
    }
}

fn build_taps(from: u32, to: u32) -> Vec<Taps> {
    let ratio = f64::from(from) / f64::from(to);
    // Scale the filter support when downscaling so all source samples contribute smoothly.
    let support_scale = ratio.max(1.0);
    let radius = LANCZOS_A * support_scale;
    let last_src = from as isize - 1;
    (0..to)
        .map(|i| {
            let centre = (f64::from(i) + 0.5) * ratio - 0.5;
            let start = (centre - radius).floor() as isize;
            let end = (centre + radius).ceil() as isize;
            let first = start.clamp(0, last_src) as usize;
            let last = end.clamp(0, last_src) as usize;
            let mut weights = vec![0.0_f64; last - first + 1];
            let mut sum = 0.0_f64;
            for src in start..=end {
                let w = lanczos((src as f64 - centre) / support_scale);
                if w != 0.0 {
                    let clamped = src.clamp(0, last_src) as usize;
                    weights[clamped - first] += w;
                    sum += w;
                }
            }
            let norm = if sum.abs() > 1e-12 { 1.0 / sum } else { 0.0 };
            Taps {
                first,
                weights: weights.into_iter().map(|w| (w * norm) as f32).collect(),
            }
        })
        .collect()
}

/// Resizes straight-alpha RGBA pixels from `from` to `to` using premultiplied Lanczos-3.
/// Returns `None` if any dimension is zero or `rgba.len()` does not match `from`.
pub fn resize_rgba(rgba: &[u8], from: (u32, u32), to: (u32, u32)) -> Option<Vec<u8>> {
    let (fw, fh) = (from.0 as usize, from.1 as usize);
    let (tw, th) = (to.0 as usize, to.1 as usize);
    if fw == 0 || fh == 0 || tw == 0 || th == 0 {
        return None;
    }
    if rgba.len() != fw.checked_mul(fh)?.checked_mul(4)? {
        return None;
    }
    if from == to {
        return Some(rgba.to_vec());
    }

    let x_taps = build_taps(from.0, to.0);
    let y_taps = build_taps(from.1, to.1);

    // Horizontal pass into premultiplied f32 buffer of size `tw x fh`.
    let mut horiz = vec![[0.0_f32; 4]; tw * fh];
    let (src_pixels, _) = rgba.as_chunks::<4>();
    for y in 0..fh {
        let src_row = &src_pixels[y * fw..(y + 1) * fw];
        let dst_row = &mut horiz[y * tw..(y + 1) * tw];
        for (dst, taps) in dst_row.iter_mut().zip(&x_taps) {
            let mut acc = [0.0_f32; 4];
            for (px, &w) in src_row[taps.first..].iter().zip(&taps.weights) {
                let a = f32::from(px[3]) / 255.0;
                acc[0] += f32::from(px[0]) * a * w;
                acc[1] += f32::from(px[1]) * a * w;
                acc[2] += f32::from(px[2]) * a * w;
                acc[3] += f32::from(px[3]) * w;
            }
            *dst = acc;
        }
    }

    // Vertical pass and unpremultiply back to straight RGBA.
    let mut out = vec![0_u8; tw * th * 4];
    let (dst_pixels, _) = out.as_chunks_mut::<4>();
    for (y, taps) in y_taps.iter().enumerate() {
        let dst_row = &mut dst_pixels[y * tw..(y + 1) * tw];
        for (x, out_px) in dst_row.iter_mut().enumerate() {
            let mut acc = [0.0_f32; 4];
            for (k, &w) in taps.weights.iter().enumerate() {
                let src = horiz[(taps.first + k) * tw + x];
                acc[0] += src[0] * w;
                acc[1] += src[1] * w;
                acc[2] += src[2] * w;
                acc[3] += src[3] * w;
            }
            let alpha_f = acc[3].clamp(0.0, 255.0);
            let alpha = (alpha_f + 0.5) as u8;
            if alpha == 0 {
                *out_px = [0, 0, 0, 0];
            } else {
                // Clamp premultiplied channels to [0, alpha_f] so Lanczos lobes cannot overshoot.
                let inv = 255.0 / alpha_f;
                let ch = |c: f32| ((c.clamp(0.0, alpha_f) * inv) + 0.5).clamp(0.0, 255.0) as u8;
                *out_px = [ch(acc[0]), ch(acc[1]), ch(acc[2]), alpha];
            }
        }
    }
    Some(out)
}
