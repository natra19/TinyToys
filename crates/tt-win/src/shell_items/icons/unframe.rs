//! A program whose largest icon is small gets it drawn by the shell in the middle of a
//! bigger, thinly framed square. The launcher wants the icon alone.

use super::IconImage;

#[cfg(test)]
mod tests;

/// The largest icon the shell frames rather than scales up.
const SMALL: u32 = 48;

/// The middle `SMALL` square of a framed icon; any other image as it is.
pub(crate) fn unframed(image: IconImage) -> IconImage {
    if !is_framed(&image) {
        return image;
    }
    let left = ((image.width - SMALL) / 2) as usize;
    let top = ((image.height - SMALL) / 2) as usize;
    let row = image.width as usize * 4;
    let rgba = image
        .rgba
        .chunks_exact(row)
        .skip(top)
        .take(SMALL as usize)
        .flat_map(|line| &line[left * 4..(left + SMALL as usize) * 4])
        .copied()
        .collect();
    IconImage {
        width: SMALL,
        height: SMALL,
        rgba,
    }
}

/// An unbroken outline along the edge, and nothing between it and the middle square.
fn is_framed(image: &IconImage) -> bool {
    let (width, height) = (image.width, image.height);
    // too small a margin cannot be told from the icon itself
    if width < SMALL + 8 || height < SMALL + 8 {
        return false;
    }
    if image.rgba.len() != (width * height * 4) as usize {
        return false;
    }
    let left = (width - SMALL) / 2;
    let top = (height - SMALL) / 2;
    image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .zip(0_u32..)
        .all(|(pixel, at)| {
            let (x, y) = (at % width, at / width);
            let from_edge = x.min(y).min(width - 1 - x).min(height - 1 - y);
            let middle = (left..left + SMALL).contains(&x) && (top..top + SMALL).contains(&y);
            match from_edge {
                // the corners may be rounded off
                0 => pixel[3] > 0 || (x.min(width - 1 - x) < 2 && y.min(height - 1 - y) < 2),
                1 => true,
                _ => middle || pixel[3] == 0,
            }
        })
}
