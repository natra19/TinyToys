//! Scaling a part of a picture for the screen: the preview's tiles, its minimap, the card's
//! thumbnail. Outputs never go through here.

use tt_core::capture::Picture;
use tt_core::capture::picture::BYTES_PER_PIXEL;

/// Source pixels looked at along each axis of one screen pixel. It bounds the cost of a small
/// zoom on a long picture.
const SAMPLES: usize = 4;

/// The area of the scaled picture to make.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Window {
    /// Screen pixels per picture pixel, across and down: a resized picture may differ.
    pub zoom: f64,
    pub zoom_y: f64,
    /// Top left corner in the scaled picture.
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl Window {
    /// The picture columns or rows `from..to` that screen pixel `at` covers.
    fn covers(zoom: f64, at: u32) -> (i64, i64) {
        let from = (f64::from(at) / zoom).floor() as i64;
        let to = (f64::from(at + 1) / zoom).floor() as i64;
        (from, to.max(from + 1))
    }

    /// The picture columns `from..to` this window reads.
    pub(crate) fn columns(&self) -> (i64, i64) {
        let last = self.x + self.width.max(1) - 1;
        (
            Self::covers(self.zoom, self.x).0,
            Self::covers(self.zoom, last).1,
        )
    }

    /// The picture rows `from..to` this window reads.
    pub(crate) fn rows(&self) -> (i64, i64) {
        let last = self.y + self.height.max(1) - 1;
        (
            Self::covers(self.zoom_y, self.y).0,
            Self::covers(self.zoom_y, last).1,
        )
    }
}

/// Up to [`SAMPLES`] places in `from..to`, inside `0..length`.
fn samples(from: i64, to: i64, origin: i64, length: u32) -> ([usize; SAMPLES], usize) {
    let count = ((to - from) as usize).min(SAMPLES);
    let mut out = [0; SAMPLES];
    for (i, place) in out.iter_mut().take(count).enumerate() {
        let at = from + (to - from) * (2 * i as i64 + 1) / (2 * count as i64);
        *place = (at - origin).clamp(0, i64::from(length) - 1) as usize;
    }
    (out, count)
}

/// The pixels of `window`, BGRA with straight alpha. `source` holds the part of the picture
/// that starts at `origin`; what it does not cover is taken from its edge.
pub(crate) fn resample(source: &Picture, origin: (i64, i64), window: Window) -> Vec<u8> {
    let mut out = vec![0; window.width as usize * window.height as usize * BYTES_PER_PIXEL];
    if source.width() == 0 || source.height() == 0 {
        return out;
    }
    let stride = source.width() as usize * BYTES_PER_PIXEL;
    let columns: Vec<_> = (0..window.width)
        .map(|i| {
            let (from, to) = Window::covers(window.zoom, window.x + i);
            samples(from, to, origin.0, source.width())
        })
        .collect();
    let pixels = source.bgra();
    let row_bytes = window.width as usize * BYTES_PER_PIXEL;
    for (j, out_row) in out.chunks_exact_mut(row_bytes.max(1)).enumerate() {
        let (from, to) = Window::covers(window.zoom_y, window.y + j as u32);
        let (rows, row_count) = samples(from, to, origin.1, source.height());
        let (screen, _) = out_row.as_chunks_mut::<BYTES_PER_PIXEL>();
        for (to, (across, across_count)) in screen.iter_mut().zip(&columns) {
            if row_count == 1 && *across_count == 1 {
                let at = rows[0] * stride + across[0] * BYTES_PER_PIXEL;
                to.copy_from_slice(&pixels[at..at + BYTES_PER_PIXEL]);
                continue;
            }
            let (mut sum, mut alpha) = ([0u32; 3], 0u32);
            for &row in &rows[..row_count] {
                for &column in &across[..*across_count] {
                    let at = row * stride + column * BYTES_PER_PIXEL;
                    let a = u32::from(pixels[at + 3]);
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u32::from(pixels[at + channel]) * a;
                    }
                    alpha += a;
                }
            }
            let count = (row_count * across_count) as u32;
            if let (Some(blue), Some(green), Some(red)) = (
                sum[0].checked_div(alpha),
                sum[1].checked_div(alpha),
                sum[2].checked_div(alpha),
            ) {
                *to = [blue as u8, green as u8, red as u8, (alpha / count) as u8];
            }
        }
    }
    out
}

/// The picture as Slint shows it.
pub(crate) fn image(width: u32, height: u32, bgra: &[u8]) -> slint::Image {
    slint::Image::from_rgba8(buffer(width, height, bgra))
}

/// The pixels of [`image`]. May be made on a worker thread.
pub(crate) fn buffer(
    width: u32,
    height: u32,
    bgra: &[u8],
) -> slint::SharedPixelBuffer<slint::Rgba8Pixel> {
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(width, height);
    for (to, from) in buffer
        .make_mut_slice()
        .iter_mut()
        .zip(bgra.as_chunks::<BYTES_PER_PIXEL>().0)
    {
        *to = slint::Rgba8Pixel {
            r: from[2],
            g: from[1],
            b: from[0],
            a: from[3],
        };
    }
    buffer
}

/// The card's picture of a capture, at most `width` by `height`: the whole picture, or the top of
/// a tall one. Never larger than the picture.
pub(crate) fn thumbnail(source: &Picture, width: u32, height: u32) -> Option<Picture> {
    let (w, h) = (f64::from(source.width()), f64::from(source.height()));
    let tall = h * f64::from(width) > 1.5 * w * f64::from(height);
    let zoom = if tall {
        f64::from(width) / w
    } else {
        (f64::from(width) / w).min(f64::from(height) / h)
    }
    .min(1.0);
    let size = |side: f64, most: u32| ((side * zoom).round() as u32).clamp(1, most);
    let window = Window {
        zoom,
        zoom_y: zoom,
        x: 0,
        y: 0,
        width: size(w, width),
        height: size(h, height),
    };
    let pixels = resample(source, (0, 0), window);
    Picture::new(window.width, window.height, pixels)
}
