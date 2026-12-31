//! The conversion on buffers made by hand, and the direction of rotated files.

use super::super::pixels::{Layout, fit, rgba};

/// A 4 x 2 picture in a buffer of 8 x 4: bright left half, dark right half.
fn buffer() -> Vec<u8> {
    let mut data = vec![0; 8 * 4 * 3 / 2];
    for y in 0..2 {
        data[y * 8..y * 8 + 2].fill(235);
        data[y * 8 + 2..y * 8 + 4].fill(16);
    }
    data[32..].fill(128);
    data
}

fn layout(turns: u32) -> Layout {
    Layout {
        stride: 8,
        rows: 4,
        area: (0, 0, 4, 2),
        bt709: true,
        full_range: false,
        turns,
    }
}

fn reds(out: &[u8]) -> Vec<u8> {
    out.iter().step_by(4).copied().collect()
}

#[test]
fn padding_is_skipped_and_the_picture_is_turned() {
    let data = buffer();
    let flat = rgba(&data, &layout(0), (4, 2)).unwrap();
    assert_eq!(reds(&flat), [255, 255, 0, 0, 255, 255, 0, 0]);
    // a quarter turn clockwise: the left side is at the top
    let turned = rgba(&data, &layout(1), (2, 4)).unwrap();
    assert_eq!(reds(&turned), [255, 255, 255, 255, 0, 0, 0, 0]);
    let turned = rgba(&data, &layout(2), (4, 2)).unwrap();
    assert_eq!(reds(&turned), [0, 0, 255, 255, 0, 0, 255, 255]);
    let turned = rgba(&data, &layout(3), (2, 4)).unwrap();
    assert_eq!(reds(&turned), [0, 0, 0, 0, 255, 255, 255, 255]);
    assert_eq!(reds(&rgba(&data, &layout(0), (2, 1)).unwrap()), [255, 0]);
}

#[test]
fn colours_follow_the_matrix_and_range() {
    let mut data = vec![81; 8 * 4];
    data.extend([90, 240].repeat(8));
    let mut as_601 = layout(0);
    as_601.bt709 = false;
    let out = rgba(&data, &as_601, (4, 2)).unwrap();
    assert!(
        out[0] >= 253 && out[1] <= 2 && out[2] <= 2,
        "{:?}",
        &out[..4]
    );
    let mut full = layout(0);
    full.full_range = true;
    let grey = rgba(&[77; 48], &full, (1, 1)).unwrap();
    assert_eq!(grey[3], 255);
}

#[test]
fn a_layout_that_does_not_fit_the_buffer_is_refused() {
    let data = buffer();
    assert!(rgba(&data[..39], &layout(0), (4, 2)).is_none());
    let mut wide = layout(0);
    wide.area = (6, 0, 4, 2);
    assert!(rgba(&data, &wide, (4, 2)).is_none());
    wide.area = (0, 0, 0, 0);
    assert!(rgba(&data, &wide, (1, 1)).is_none());
    assert!(rgba(&data, &layout(0), (5, 2)).is_none());
}

#[test]
fn pictures_are_fitted_without_enlarging() {
    assert_eq!(fit((1920, 1080), (760, 500)), (760, 428));
    assert_eq!(fit((100, 1000), (760, 500)), (50, 500));
    assert_eq!(fit((64, 64), (760, 500)), (64, 64));
    assert_eq!(fit((4000, 2), (100, 100)), (100, 1));
}
