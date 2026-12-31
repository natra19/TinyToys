//! The size and bit rate of the video.

/// Smallest side of a video.
pub const MIN_SIDE: u32 = 64;
/// Larger pictures are scaled down to fit this.
pub const MAX_WIDTH: u32 = 4096;
pub const MAX_HEIGHT: u32 = 2304;

const FULL_HD_PIXELS: u64 = 1920 * 1080;
const MIN_BIT_RATE: u64 = 500_000;
const MAX_BIT_RATE: u64 = 40_000_000;

/// What is cut out of the monitor and how large it is encoded; all sides are even.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sizes {
    /// The part of the region that is used, from its top left corner.
    pub crop: (u32, u32),
    pub video: (u32, u32),
}

/// `None` when the region is smaller than [`MIN_SIDE`] on a side.
pub fn sizes(width: u32, height: u32) -> Option<Sizes> {
    let crop = (even(width), even(height));
    if crop.0 < MIN_SIDE || crop.1 < MIN_SIDE {
        return None;
    }
    let video = if crop.0 <= MAX_WIDTH && crop.1 <= MAX_HEIGHT {
        crop
    } else {
        let (w, h) = (u64::from(crop.0), u64::from(crop.1));
        // Whichever side is further over its limit decides the scale.
        let (num, den) = if w * u64::from(MAX_HEIGHT) >= h * u64::from(MAX_WIDTH) {
            (u64::from(MAX_WIDTH), w)
        } else {
            (u64::from(MAX_HEIGHT), h)
        };
        let scaled = |side: u64| even((side * num / den) as u32).max(MIN_SIDE);
        (scaled(w), scaled(h))
    };
    Some(Sizes { crop, video })
}

/// About 8 Mbit/s for 1080p30 and 12 Mbit/s for 1080p60, by the number of pixels, at most 40.
pub fn bit_rate(video: (u32, u32), frame_rate: u32) -> u32 {
    let full_hd: u64 = if frame_rate > 30 {
        12_000_000
    } else {
        8_000_000
    };
    let pixels = u64::from(video.0) * u64::from(video.1);
    (pixels * full_hd / FULL_HD_PIXELS).clamp(MIN_BIT_RATE, MAX_BIT_RATE) as u32
}

/// Memory the pictures waiting for the encoder may take.
const MAX_BACKLOG_BYTES: u64 = 256 * 1024 * 1024;
const MIN_BACKLOG: u64 = 8;
const MAX_BACKLOG: u64 = 60;

/// ITU-T H.264 table A-1: level times ten, macroblocks a second, macroblocks a picture. Level
/// 5.2 is the highest the Windows encoders name below level 6.
const LEVELS: [(u32, u64, u64); 8] = [
    (30, 40_500, 1_620),
    (31, 108_000, 3_600),
    (32, 216_000, 5_120),
    (40, 245_760, 8_192),
    (42, 522_240, 8_704),
    (50, 589_824, 22_080),
    (51, 983_040, 36_864),
    (52, 2_073_600, 36_864),
];
const FALLBACK_RATE: u32 = 30;

/// The lowest H.264 level, times ten, that takes this size at this rate.
pub fn level(video: (u32, u32), frame_rate: u32) -> Option<u32> {
    let blocks = u64::from(video.0.div_ceil(16)) * u64::from(video.1.div_ceil(16));
    LEVELS
        .iter()
        .find(|&&(_, rate, size)| blocks <= size && blocks * u64::from(frame_rate) <= rate)
        .map(|&(level, ..)| level)
}

/// The rate that is recorded: the wanted one, or 30 when no level takes the size at it. Every
/// size [`sizes`] gives has a level at 30.
pub fn frame_rate(video: (u32, u32), wanted: u32) -> u32 {
    if level(video, wanted).is_some() {
        wanted
    } else {
        FALLBACK_RATE
    }
}

/// Frames the encoder may be behind, by the bytes of one picture.
pub fn backlog_limit(picture_bytes: usize) -> u64 {
    (MAX_BACKLOG_BYTES / (picture_bytes as u64).max(1)).clamp(MIN_BACKLOG, MAX_BACKLOG)
}

fn even(side: u32) -> u32 {
    side & !1
}
