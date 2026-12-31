use std::time::Duration;

use super::frame::{Frame, changed, make};
use super::palette::{MAX_COLOURS, Rgb, index};
use super::scale::Scaler;
use super::*;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

#[test]
fn wide_areas_are_scaled_to_960_in_proportion() {
    assert_eq!(output_size(1920, 1080), (960, 540));
    assert_eq!(output_size(961, 101), (960, 101));
    assert_eq!(output_size(960, 2000), (960, 2000));
    assert_eq!(output_size(64, 64), (64, 64));
    assert_eq!(output_size(4096, 2), (960, 1));
}

#[test]
fn rounding_of_the_delays_does_not_add_up() {
    let step = Duration::from_nanos(1_000_000_000 / u64::from(FRAME_RATE));
    let total: u32 = (0..450)
        .map(|i| u32::from(delay(step * i, step * (i + 1))))
        .sum();
    assert_eq!(total, 3000);
    assert_eq!(delay(ms(0), step), 7);
    assert_eq!(delay(step, step * 2), 6);
    assert_eq!(delay(ms(10), ms(10)), 0);
}

/// Every pixel holds its own position.
fn numbered(width: u32, height: u32) -> Vec<u8> {
    (0..height)
        .flat_map(|y| (0..width).flat_map(move |x| [x as u8, y as u8, (x + y) as u8, 255]))
        .collect()
}

#[test]
fn a_picture_of_the_same_size_only_changes_its_order_to_rgb() {
    let out = Scaler::new((3, 2), (3, 2)).scale(&numbered(3, 2)).unwrap();
    assert_eq!(out.len(), 18);
    assert_eq!(out[15..], [3, 1, 2]);
}

#[test]
fn scaling_averages_the_covered_area() {
    // black and white columns become grey, not one of the two
    let columns: Vec<u8> = (0..16)
        .flat_map(|i| if i % 2 == 0 { [0, 0, 0, 255] } else { [255; 4] })
        .collect();
    let half = Scaler::new((4, 4), (2, 2)).scale(&columns).unwrap();
    assert_eq!(half, [128; 12]);
    // 3 onto 2: the middle pixel is shared
    let row = [0, 0, 0, 255, 90, 90, 90, 255, 180, 180, 180, 255];
    let out = Scaler::new((3, 1), (2, 1)).scale(&row).unwrap();
    assert_eq!(out, [30, 30, 30, 150, 150, 150]);
}

#[test]
fn flat_colours_survive_any_scale() {
    for to in [(1, 1), (7, 5), (99, 61), (100, 62)] {
        let scaler = Scaler::new((100, 62), to);
        let out = scaler.scale(&[10, 200, 255, 255].repeat(6200)).unwrap();
        assert_eq!(out.len(), scaler.length());
        assert!(out.as_chunks::<3>().0.iter().all(|p| *p == [255, 200, 10]));
    }
    assert!(Scaler::new((4, 4), (2, 2)).scale(&[0; 60]).is_none());
}

#[test]
fn few_colours_are_kept_exactly() {
    let pixels: Vec<Rgb> = (0..2000u32).map(|i| [(i % 255) as u8, 7, 9]).collect();
    let indexed = index(pixels.iter().copied());
    assert_eq!(indexed.colours.len(), MAX_COLOURS);
    let back: Vec<Rgb> = indexed
        .indices
        .iter()
        .map(|&i| indexed.colours[usize::from(i)])
        .collect();
    assert_eq!(back, pixels);
}

#[test]
fn many_colours_are_reduced_and_frequent_ones_stay_exact() {
    let mut pixels = vec![[243, 243, 243]; 50_000];
    pixels.extend(std::iter::repeat_n([0, 95, 184], 3_000));
    pixels.extend((0..65_536u32).map(|i| [(i >> 8) as u8, i as u8, 128]));
    let indexed = index(pixels.iter().copied());
    assert!(indexed.colours.len() <= MAX_COLOURS);
    assert_eq!(indexed.indices.len(), pixels.len());
    let shown = |i: usize| indexed.colours[usize::from(indexed.indices[i])];
    assert_eq!(shown(0), [243, 243, 243]);
    assert_eq!(shown(50_000), [0, 95, 184]);
    let error: u64 = (0..pixels.len())
        .map(|i| {
            (0..3)
                .map(|c| u64::from(shown(i)[c].abs_diff(pixels[i][c])))
                .sum::<u64>()
        })
        .sum();
    assert!(error / (pixels.len() as u64 * 3) < 8);
}

/// Draws `frame` over an RGB canvas `width` wide.
fn draw(canvas: &mut [u8], width: u32, frame: &Frame) {
    for (i, &pixel) in frame.pixels.iter().enumerate() {
        if Some(pixel) == frame.transparent {
            continue;
        }
        let x = frame.left + i as u32 % frame.width;
        let y = frame.top + i as u32 / frame.width;
        let at = ((y * width + x) * 3) as usize;
        let from = usize::from(pixel) * 3;
        canvas[at..at + 3].copy_from_slice(&frame.palette[from..from + 3]);
    }
}

#[test]
fn only_the_changed_rectangle_is_drawn() {
    let (width, height) = (20u32, 10u32);
    let before = vec![50; (width * height * 3) as usize];
    let mut after = before.clone();
    for (x, y) in [(3, 2), (7, 5)] {
        after[((y * width + x) * 3 + 2) as usize] = 200;
    }
    assert_eq!(changed(&before, &after, width), Some((3, 2, 5, 4)));
    let frame = make(Some(&before), &after, width).unwrap();
    assert_eq!(
        (frame.left, frame.top, frame.width, frame.height),
        (3, 2, 5, 4)
    );
    let transparent = frame.transparent.unwrap();
    assert_eq!(
        frame.pixels.iter().filter(|&&p| p != transparent).count(),
        2
    );
    assert_eq!(frame.palette.len(), 2 * 3);
    let mut canvas = before.clone();
    draw(&mut canvas, width, &frame);
    assert_eq!(canvas, after);
}

#[test]
fn the_first_picture_is_whole_and_an_equal_one_is_none() {
    let picture = vec![9; 4 * 3 * 3];
    let frame = make(None, &picture, 4).unwrap();
    assert_eq!((frame.width, frame.height, frame.transparent), (4, 3, None));
    assert!(make(Some(&picture), &picture, 4).is_none());
}

#[test]
fn rings_are_drawn_around_a_press_and_cut_at_the_edges() {
    let mut picture = vec![0; 60 * 40 * 4];
    draw_rings(
        &mut picture,
        60,
        &[(30, 20), (0, 0), (-500, 9000), (i32::MAX, 0)],
    );
    let at = |x: usize, y: usize| picture[(y * 60 + x) * 4 + 2];
    assert_eq!(at(30, 20), 0);
    assert_eq!(at(30 + 16, 20), 217);
    assert_eq!(at(30 + 19, 20), 0);
    assert_eq!(at(16, 0), 217);
}
