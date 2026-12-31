//! HDR to standard colour: scRGB half floats to 8-bit sRGB, with the SDR white level as white.
//!
//! Per channel: the value is divided by the white level; up to 1.0 it keeps its place, so SDR
//! content comes back with its own 8-bit values (within ±1); anything brighter is white, because
//! 8 bits have no code above white to roll into without moving SDR colours. Negative values
//! (colours outside sRGB) and NaN are 0, positive infinity is white.

use super::picture::{BYTES_PER_PIXEL, Picture};

/// Bytes of one scRGB pixel: red, green, blue, alpha, each a little-endian half float.
const BYTES_PER_SOURCE_PIXEL: usize = 8;
/// The half float 1.0.
const OPAQUE: u16 = 0x3C00;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ToneMapError {
    #[error("the frame does not have the size it says")]
    Length,
    #[error("not enough memory for this picture")]
    Memory,
}

/// `data` holds `width * height` pixels as `R16G16B16A16_FLOAT`, premultiplied alpha, rows
/// without padding. `sdr_white` is the white level in scRGB units (1.0 = 80 nits); a level that
/// is not a positive number counts as 1.0.
pub fn tone_map(
    width: u32,
    height: u32,
    data: &[u8],
    sdr_white: f32,
) -> Result<Picture, ToneMapError> {
    let pixels =
        usize::try_from(u64::from(width) * u64::from(height)).map_err(|_| ToneMapError::Length)?;
    if pixels.checked_mul(BYTES_PER_SOURCE_PIXEL) != Some(data.len()) {
        return Err(ToneMapError::Length);
    }
    let white = if sdr_white.is_finite() && sdr_white > 0.0 {
        sdr_white
    } else {
        1.0
    };
    // All half floats there are, encoded once: an opaque pixel is then three look-ups.
    let codes: Vec<u8> = (0..=u16::MAX)
        .map(|bits| encode(half(bits) / white))
        .collect();
    let mut bgra = Vec::new();
    bgra.try_reserve_exact(pixels * BYTES_PER_PIXEL)
        .map_err(|_| ToneMapError::Memory)?;
    bgra.resize(pixels * BYTES_PER_PIXEL, 0);
    let (source, _) = data.as_chunks::<BYTES_PER_SOURCE_PIXEL>();
    let (out, _) = bgra.as_chunks_mut::<BYTES_PER_PIXEL>();
    for (from, to) in source.iter().zip(out) {
        let channel = |i: usize| u16::from_le_bytes([from[2 * i], from[2 * i + 1]]);
        let [r, g, b, a] = [channel(0), channel(1), channel(2), channel(3)];
        if a == OPAQUE {
            *to = [
                codes[usize::from(b)],
                codes[usize::from(g)],
                codes[usize::from(r)],
                255,
            ];
        } else {
            *to = translucent([r, g, b], half(a), white);
        }
    }
    Picture::new(width, height, bgra).ok_or(ToneMapError::Length)
}

/// A pixel of a window's rounded corner: colour is taken out of the premultiplication first.
fn translucent(rgb: [u16; 3], alpha: f32, white: f32) -> [u8; 4] {
    let alpha = unit(alpha);
    let code = (alpha * 255.0).round() as u8;
    if code == 0 {
        return [0; 4];
    }
    let [r, g, b] = rgb.map(|bits| encode(half(bits) / alpha / white));
    [b, g, r, code]
}

/// The sRGB code of a linear value where 1.0 is SDR white.
fn encode(linear: f32) -> u8 {
    let linear = unit(linear);
    let srgb = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (srgb * 255.0).round() as u8
}

/// Cut to 0..=1; NaN is 0.
fn unit(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The value of an IEEE 754 half float.
fn half(bits: u16) -> f32 {
    let sign = if bits & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exponent = (bits >> 10) & 0x1F;
    let fraction = f32::from(bits & 0x3FF);
    sign * match exponent {
        0 => fraction * (-24.0f32).exp2(),
        31 if fraction == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        _ => (1.0 + fraction / 1024.0) * f32::from(exponent as i16 - 15).exp2(),
    }
}

#[cfg(test)]
mod tests;
