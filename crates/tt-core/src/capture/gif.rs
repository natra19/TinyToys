//! The pure part of a GIF recording: its limits, size, timing and pictures. Writing the file is
//! the Windows layer's job.

use std::time::Duration;

use super::record::clicks::RADIUS;

pub mod frame;
pub mod palette;
pub mod scale;

#[cfg(test)]
mod tests;

/// Longest GIF recording.
pub const MAX_LENGTH: Duration = Duration::from_secs(30);
/// Most pictures a second.
pub const FRAME_RATE: u32 = 15;
/// Wider areas are scaled down.
pub const MAX_WIDTH: u32 = 960;

/// Shortest delay players honour, in hundredths of a second: below it they wait 100 ms.
pub const MIN_DELAY: u16 = 2;

/// The size of the GIF of an area: at most [`MAX_WIDTH`] wide, in proportion, never empty.
pub fn output_size(width: u32, height: u32) -> (u32, u32) {
    let (width, height) = (width.max(1), height.max(1));
    if width <= MAX_WIDTH {
        return (width, height);
    }
    let scaled =
        (u64::from(height) * u64::from(MAX_WIDTH) + u64::from(width) / 2) / u64::from(width);
    (MAX_WIDTH, (scaled as u32).max(1))
}

/// The delay of a picture shown from `from` until `until`, both measured from the start of the
/// recording. The two ends are rounded, not the length, so the rounding never adds up.
pub fn delay(from: Duration, until: Duration) -> u16 {
    let hundredths = |time: Duration| (time.as_micros() + 5_000) / 10_000;
    let delay = hundredths(until).saturating_sub(hundredths(from));
    u16::try_from(delay).unwrap_or(u16::MAX)
}

/// Draws a ring around each press into a BGRA picture `width` wide, as the video has them.
pub fn draw_rings(bgra: &mut [u8], width: u32, rings: &[(i32, i32)]) {
    const EDGE: f32 = 4.0;
    // Blue, green, red of the ring, and how much of it covers the picture, out of 100.
    const COLOUR: [u32; 3] = [0, 204, 255];
    const COVER: u32 = 85;
    let row = width as usize * 4;
    if row == 0 {
        return;
    }
    let height = (bgra.len() / row) as i32;
    let reach = RADIUS.ceil() as i32;
    for &(cx, cy) in rings {
        for y in cy.saturating_sub(reach).max(0)..cy.saturating_add(reach).min(height) {
            for x in cx.saturating_sub(reach).max(0)..cx.saturating_add(reach).min(width as i32) {
                // The centre of the pixel.
                let from = ((x - cx) as f32 + 0.5).hypot((y - cy) as f32 + 0.5);
                if !(RADIUS - EDGE..=RADIUS).contains(&from) {
                    continue;
                }
                let at = y as usize * row + x as usize * 4;
                for (value, ring) in bgra[at..at + 3].iter_mut().zip(COLOUR) {
                    *value = ((u32::from(*value) * (100 - COVER) + ring * COVER + 50) / 100) as u8;
                }
            }
        }
    }
}
