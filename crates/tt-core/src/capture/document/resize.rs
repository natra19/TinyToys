//! The size the cropped picture comes out at. It is kept as a factor per side, so that a later
//! crop keeps the scale and the shapes, which stay in pixels of the base picture, scale with it.

use crate::capture::geometry::Rect;

/// Longest side of a resized picture.
pub const MAX_OUTPUT_SIDE: u32 = 30_000;
/// Most bytes a resized picture takes, four a pixel: 100 million pixels.
pub const MAX_OUTPUT_BYTES: u64 = 400_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ResizeError {
    #[error("a side of the picture is under 1 px")]
    TooSmall,
    #[error("the picture is over the largest size")]
    TooLarge,
}

/// Whether a picture of this size can be made.
pub fn check_size(width: u32, height: u32) -> Result<(), ResizeError> {
    if width == 0 || height == 0 {
        return Err(ResizeError::TooSmall);
    }
    // the sides first: their product is then far from overflowing
    if width > MAX_OUTPUT_SIDE
        || height > MAX_OUTPUT_SIDE
        || u64::from(width) * u64::from(height) * 4 > MAX_OUTPUT_BYTES
    {
        return Err(ResizeError::TooLarge);
    }
    Ok(())
}

/// One side: the output is `to` pixels for every `from` of the base picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Ratio {
    to: u32,
    from: u32,
}

impl Ratio {
    fn apply(self, length: u32) -> u32 {
        let from = u64::from(self.from);
        let scaled = (u64::from(length) * u64::from(self.to) + from / 2) / from;
        u32::try_from(scaled.max(1)).unwrap_or(u32::MAX)
    }
}

/// Across and down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Scaling {
    across: Ratio,
    down: Ratio,
}

impl Scaling {
    /// What makes `crop` come out at `width` by `height`; `None` when that is its own size.
    pub(super) fn between(crop: Rect, width: u32, height: u32) -> Option<Self> {
        ((width, height) != (crop.width, crop.height)).then_some(Self {
            across: Ratio {
                to: width,
                from: crop.width,
            },
            down: Ratio {
                to: height,
                from: crop.height,
            },
        })
    }

    pub(super) fn apply(self, width: u32, height: u32) -> (u32, u32) {
        (self.across.apply(width), self.down.apply(height))
    }
}
