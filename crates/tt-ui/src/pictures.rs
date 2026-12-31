//! Pictures the glass popups prepare off the UI thread, as straight-alpha RGBA: the soft
//! shadow under an icon.

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

#[cfg(test)]
mod tests;

/// Room around an icon for its shadow, on each side, for an icon 40 pixels wide.
pub const SHADOW_PADDING: f32 = 6.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Bitmap {
    /// For the thread that draws.
    pub fn image(&self) -> Image {
        let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(self.width, self.height);
        let bytes = buffer.make_mut_bytes();
        let length = bytes.len().min(self.rgba.len());
        bytes[..length].copy_from_slice(&self.rgba[..length]);
        Image::from_rgba8(buffer)
    }
}

/// One channel of coverage, 0 to 1, row by row.
struct Mask {
    width: usize,
    height: usize,
    values: Vec<f32>,
}

impl Mask {
    fn blur(&mut self, sigma: f32) {
        let radius = (sigma * 3.0).ceil() as usize;
        let weights: Vec<f32> = (0..=2 * radius)
            .map(|i| {
                let d = i as f32 - radius as f32;
                (-d * d / (2.0 * sigma * sigma)).exp()
            })
            .collect();
        let total: f32 = weights.iter().sum();
        let (width, height) = (self.width, self.height);
        for across in [true, false] {
            let from = std::mem::take(&mut self.values);
            self.values = (0..width * height)
                .map(|at| {
                    let (x, y) = (at % width, at / width);
                    let (here, end, step) = if across {
                        (x, width, 1)
                    } else {
                        (y, height, width)
                    };
                    let sum: f32 = weights
                        .iter()
                        .enumerate()
                        .filter_map(|(i, weight)| {
                            let there = (here + i).checked_sub(radius).filter(|&n| n < end)?;
                            Some(weight * from[at - here * step + there * step])
                        })
                        .sum();
                    sum / total
                })
                .collect();
        }
    }

    fn paint(&self, [r, g, b]: [u8; 3], strength: f32) -> Bitmap {
        let rgba = self
            .values
            .iter()
            .flat_map(|value| {
                let alpha = (value * strength * 255.0).round().clamp(0.0, 255.0);
                [r, g, b, alpha as u8]
            })
            .collect();
        Bitmap {
            width: self.width as u32,
            height: self.height as u32,
            rgba,
        }
    }
}

/// The contact shadow of an icon: its shape, blurred, a fifth black and a little lower, with
/// `SHADOW_PADDING` (for an icon 40 wide) around it. `None` when the pixels do not fill the
/// size.
pub fn contact_shadow(rgba: &[u8], width: u32, height: u32) -> Option<Bitmap> {
    let (side, tall) = (width as usize, height as usize);
    if side == 0 || tall == 0 || rgba.len() != side * tall * 4 {
        return None;
    }
    // the design's numbers are for an icon 40 wide
    let unit = side as f32 / 40.0;
    let pad = (SHADOW_PADDING * unit).round() as usize;
    let drop = (2.0 * unit).round() as usize;
    let (width, height) = (side + 2 * pad, tall + 2 * pad);
    let mut mask = Mask {
        width,
        height,
        values: vec![0.0; width * height],
    };
    for (at, pixel) in rgba.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (at % side + pad, at / side + pad + drop);
        if y < height {
            mask.values[y * width + x] = f32::from(pixel[3]) / 255.0;
        }
    }
    mask.blur(1.5 * unit);
    Some(mask.paint([0, 0, 0], 0.2))
}
