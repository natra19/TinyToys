use tt_core::capture::{Point, Rect};

use super::Shot;
use super::pixels::{compose, intersect, to_core, to_window, unpad, unpremultiply};
use crate::grab::GrabError;
use crate::window_style;

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point { x, y },
        width,
        height,
    }
}

/// Pixel (column, row) is [column, row, mark, 0], the fourth byte as GDI leaves it.
fn numbered(width: u32, height: u32, mark: u8) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, mark, 0]))
        .collect()
}

fn pixel(picture: &tt_core::capture::Picture, x: u32, y: u32) -> [u8; 4] {
    let at = ((y * picture.width() + x) * 4) as usize;
    picture.bgra()[at..at + 4].try_into().expect("four bytes")
}

#[test]
fn intersections_work_left_of_and_above_the_primary_monitor() {
    let monitor = rect(-1920, -200, 1920, 1080);
    assert_eq!(
        intersect(rect(-10, -300, 50, 150), monitor),
        Some(rect(-10, -200, 10, 50))
    );
    assert_eq!(intersect(rect(0, 0, 5, 5), monitor), None);
    assert_eq!(intersect(rect(-5, 0, 0, 5), monitor), None);
}

#[test]
fn a_selection_across_monitors_is_joined_and_the_gap_is_transparent() {
    let (left, right) = (numbered(4, 4, 1), numbered(4, 4, 2));
    // The right monitor sits two rows lower.
    let sources = [
        (rect(-4, 0, 4, 4), left.as_slice()),
        (rect(0, 2, 4, 4), right.as_slice()),
    ];
    let picture = compose(rect(-2, 1, 4, 3), &sources).expect("on two monitors");
    assert_eq!((picture.width(), picture.height()), (4, 3));
    assert_eq!(pixel(&picture, 0, 0), [2, 1, 1, 255]);
    assert_eq!(pixel(&picture, 1, 2), [3, 3, 1, 255]);
    assert_eq!(pixel(&picture, 2, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(&picture, 2, 1), [0, 0, 2, 255]);
    assert_eq!(pixel(&picture, 3, 2), [1, 1, 2, 255]);
}

#[test]
fn an_area_on_no_monitor_or_an_empty_one_is_an_error() {
    let bitmap = numbered(4, 4, 1);
    let sources = [(rect(0, 0, 4, 4), bitmap.as_slice())];
    for area in [rect(4, 0, 2, 2), rect(1, 1, 0, 3)] {
        assert!(matches!(compose(area, &sources), Err(GrabError::Empty)));
    }
    assert!(matches!(
        compose(rect(0, 0, u32::MAX, u32::MAX), &sources),
        Err(GrabError::Memory)
    ));
}

#[test]
fn signed_and_unsigned_rectangles_convert() {
    let signed = window_style::Rect {
        x: -7,
        y: 3,
        width: 5,
        height: 6,
    };
    assert_eq!(to_core(signed), rect(-7, 3, 5, 6));
    assert_eq!(to_window(rect(-7, 3, 5, 6)), Some(signed));
    assert_eq!(to_window(rect(0, 0, u32::MAX, 1)), None);
}

#[test]
fn row_padding_is_removed() {
    let padded = [1, 2, 0, 0, 3, 4, 0, 0, 5, 6];
    assert_eq!(unpad(&padded, 4, 2, 3), Some(vec![1, 2, 3, 4, 5, 6]));
    assert_eq!(unpad(&padded, 4, 2, 4), None);
    assert_eq!(unpad(&padded, 2, 4, 1), None);
}

#[test]
fn premultiplied_pixels_become_straight() {
    let mut pixels = [10, 20, 30, 255, 64, 32, 0, 128, 9, 9, 9, 0];
    unpremultiply(&mut pixels);
    assert_eq!(pixels, [10, 20, 30, 255, 128, 64, 0, 128, 0, 0, 0, 0]);
}

#[test]
fn a_bitmap_is_black_writable_and_readable() {
    let mut shot = Shot::new(window_style::Rect {
        x: -3,
        y: 0,
        width: 3,
        height: 2,
    })
    .expect("a memory bitmap needs no screen");
    assert_eq!(shot.bgra(), [0; 24]);
    shot.bgra_mut()[20..].copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(shot.bgra()[20..], [1, 2, 3, 4]);
}
