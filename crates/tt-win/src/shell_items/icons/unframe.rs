//! A program whose largest icon is small gets it drawn by the shell in the middle of a
//! bigger, thinly framed square. The launcher wants the icon alone.

use super::IconImage;

#[cfg(test)]
mod tests;

/// The side of the icon inside a frame: 48 px times the scale Windows started with (100 to
/// 300 %).
const SMALL: [u32; 8] = [48, 60, 72, 84, 96, 108, 120, 144];
/// How thick the frame gets: 1 or 2 px up to 96 px, 5 px (a line and a soft inner glow) at 256.
const BAND: u32 = 5;

/// The middle square of a framed icon; any other image as it is.
pub(crate) fn unframed(image: IconImage) -> IconImage {
    let Some(small) = framed(&image) else {
        return image;
    };
    let left = ((image.width - small) / 2) as usize;
    let top = ((image.height - small) / 2) as usize;
    let row = image.width as usize * 4;
    let rgba = image
        .rgba
        .chunks_exact(row)
        .skip(top)
        .take(small as usize)
        .flat_map(|line| &line[left * 4..(left + small as usize) * 4])
        .copied()
        .collect();
    IconImage {
        width: small,
        height: small,
        rgba,
    }
}

/// The side of the icon in the frame: an unbroken outline along the edge, at most a faint glow
/// inside it, and nothing between that and the middle square.
fn framed(image: &IconImage) -> Option<u32> {
    let (width, height) = (image.width, image.height);
    if image.rgba.len() != (width * height * 4) as usize {
        return None;
    }
    // how far the pixels between the frame and the icon reach from the centre, doubled
    let mut reach = 0;
    for (pixel, at) in image.rgba.as_chunks::<4>().0.iter().zip(0_u32..) {
        let (x, y) = (at % width, at / width);
        let from_edge = x.min(y).min(width - 1 - x).min(height - 1 - y);
        let is_frame = match from_edge {
            // the corners may be rounded off
            0 => pixel[3] > 0 || (x.min(width - 1 - x) < 2 && y.min(height - 1 - y) < 2),
            1 => true,
            2..BAND => pixel[3] < 128,
            _ => {
                if pixel[3] > 0 {
                    let across = (2 * x + 1).abs_diff(width);
                    let down = (2 * y + 1).abs_diff(height);
                    reach = reach.max(across.max(down) + 1);
                }
                true
            }
        };
        if !is_frame {
            return None;
        }
    }
    // too small a margin cannot be told from the icon itself
    SMALL
        .into_iter()
        .find(|small| reach <= *small)
        .filter(|small| small + 2 * BAND <= width.min(height))
}
