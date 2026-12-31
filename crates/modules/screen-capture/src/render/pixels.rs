//! Work on the bytes of a region: blending, hiding, and alpha.

use tt_core::capture::Rect;
use tt_core::capture::picture::BYTES_PER_PIXEL;

use super::RenderError;

/// Premultiplies in place, as the drawing needs. Returns the straight pixels when any was not
/// opaque, so that untouched ones can come back bit for bit.
pub(super) fn premultiply(bytes: &mut [u8]) -> Result<Option<Vec<u8>>, RenderError> {
    if bytes
        .as_chunks::<BYTES_PER_PIXEL>()
        .0
        .iter()
        .all(|p| p[3] == 255)
    {
        return Ok(None);
    }
    let mut original = Vec::new();
    original
        .try_reserve_exact(bytes.len())
        .map_err(|_| RenderError::Memory)?;
    original.extend_from_slice(bytes);
    for pixel in bytes.as_chunks_mut::<BYTES_PER_PIXEL>().0 {
        let alpha = pixel[3];
        for channel in &mut pixel[..3] {
            *channel = mix(*channel, 0, alpha);
        }
    }
    Ok(Some(original))
}

pub(super) fn unpremultiply(bytes: &mut [u8], original: &[u8]) {
    let (pixels, _) = bytes.as_chunks_mut::<BYTES_PER_PIXEL>();
    let pairs = pixels
        .iter_mut()
        .zip(original.as_chunks::<BYTES_PER_PIXEL>().0);
    for (pixel, before) in pairs {
        let alpha = pixel[3];
        if alpha == 255 {
            continue;
        }
        let untouched =
            alpha == before[3] && (0..3).all(|i| pixel[i] == mix(before[i], 0, before[3]));
        if untouched {
            pixel.copy_from_slice(before);
        } else {
            for channel in &mut pixel[..3] {
                let straight = (u32::from(*channel) * 255 + u32::from(alpha) / 2)
                    .checked_div(u32::from(alpha))
                    .unwrap_or(0);
                *channel = straight.min(255) as u8;
            }
        }
    }
}

/// `over` with weight `alpha` on top of `under`, rounded.
pub(super) fn mix(over: u8, under: u8, alpha: u8) -> u8 {
    let alpha = u32::from(alpha);
    ((u32::from(over) * alpha + u32::from(under) * (255 - alpha) + 127) / 255) as u8
}

/// Paints an opaque `bgr` over one premultiplied pixel with `alpha`.
pub(super) fn blend(pixel: &mut [u8], bgr: [u8; 3], alpha: u8) {
    for (channel, colour) in pixel.iter_mut().zip(bgr) {
        *channel = mix(colour, *channel, alpha);
    }
    pixel[3] = mix(255, pixel[3], alpha);
}

/// A part of a buffer of rows `stride` bytes long.
#[derive(Clone, Copy)]
pub(super) struct Span {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

impl Span {
    /// The part of `rect` that lies in `frame`, as a span of the buffer holding `frame`.
    pub(super) fn of(rect: Rect, frame: Rect) -> Option<Self> {
        let on = rect.intersect(frame)?;
        Some(Self {
            x: (on.left() - frame.left()) as usize,
            y: (on.top() - frame.top()) as usize,
            width: on.width as usize,
            height: on.height as usize,
        })
    }

    /// The byte ranges of its rows.
    pub(super) fn rows(self, stride: usize) -> impl Iterator<Item = std::ops::Range<usize>> {
        (self.y..self.y + self.height).map(move |y| {
            let start = y * stride + self.x * BYTES_PER_PIXEL;
            start..start + self.width * BYTES_PER_PIXEL
        })
    }
}

/// Every pixel of the span through `change`.
pub(super) fn for_each(
    bytes: &mut [u8],
    stride: usize,
    span: Span,
    mut change: impl FnMut(&mut [u8]),
) {
    for row in span.rows(stride) {
        for pixel in bytes[row].as_chunks_mut::<BYTES_PER_PIXEL>().0 {
            change(pixel);
        }
    }
}
