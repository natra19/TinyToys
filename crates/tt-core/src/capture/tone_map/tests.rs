use super::*;

/// The half float nearest to `value`, truncated; enough for test input.
fn to_half(value: f32) -> u16 {
    if value == 0.0 {
        return 0;
    }
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    if exponent <= 0 {
        return sign | (value.abs() / (-24.0f32).exp2()).round() as u16;
    }
    let rounded = ((exponent as u32) << 10) + (((bits & 0x7F_FFFF) + 0x1000) >> 13);
    sign | rounded.min(0x7C00) as u16
}

fn frame(pixels: &[[f32; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flatten()
        .flat_map(|&v| {
            let bits = if v.is_nan() { 0x7E00 } else { to_half(v) };
            bits.to_le_bytes()
        })
        .collect()
}

fn linear(code: u8) -> f32 {
    let c = f32::from(code) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn map(pixels: &[[f32; 4]], white: f32) -> Vec<u8> {
    let width = pixels.len() as u32;
    tone_map(width, 1, &frame(pixels), white)
        .expect("tone map")
        .into_bgra()
}

#[test]
fn sdr_content_keeps_its_eight_bit_values_at_any_white_level() {
    for white in [1.0, 1.5, 2.5, 3.0, 6.0] {
        let pixels: Vec<[f32; 4]> = (0..=255)
            .map(|c| {
                let other = 255 - c;
                [
                    linear(c) * white,
                    linear(other) * white,
                    linear(c / 2) * white,
                    1.0,
                ]
            })
            .collect();
        let out = map(&pixels, white);
        for (c, pixel) in (0..=255u8).zip(out.as_chunks::<4>().0) {
            for (got, wanted) in pixel.iter().zip([c / 2, 255 - c, c, 255]) {
                assert!(
                    got.abs_diff(wanted) <= 1,
                    "white {white}, code {c}: {pixel:?}"
                );
            }
        }
    }
}

#[test]
fn golden_values_of_hostile_and_bright_input() {
    let out = map(
        &[
            [f32::NAN, -1.0, f32::NEG_INFINITY, 1.0],
            [f32::INFINITY, 125.0, 1.0001, 1.0],
            // 0.5 linear is code 188; 0.0 and 0.18 are 0 and 118.
            [0.5, 0.0, 0.18, 1.0],
        ],
        1.0,
    );
    assert_eq!(out, [0, 0, 0, 255, 255, 255, 255, 255, 118, 0, 188, 255]);
}

#[test]
fn a_white_level_that_is_no_number_counts_as_one() {
    for white in [0.0, -2.0, f32::NAN, f32::INFINITY] {
        assert_eq!(map(&[[0.5, 0.5, 0.5, 1.0]], white), [188, 188, 188, 255]);
    }
}

#[test]
fn translucent_corners_come_out_straight() {
    let out = map(
        &[
            [0.25, 0.25, 0.25, 0.5],
            [0.3, 0.3, 0.3, 0.0],
            [0.3, 0.3, 0.3, f32::NAN],
        ],
        1.0,
    );
    assert_eq!(out, [188, 188, 188, 128, 0, 0, 0, 0, 0, 0, 0, 0]);
}

#[test]
fn a_wrong_length_is_refused() {
    assert_eq!(tone_map(2, 1, &[0; 8], 1.0), Err(ToneMapError::Length));
    assert_eq!(
        tone_map(u32::MAX, u32::MAX, &[], 1.0),
        Err(ToneMapError::Length)
    );
}

#[test]
fn half_floats_are_read_as_ieee_says() {
    assert_eq!(half(0x3C00), 1.0);
    assert_eq!(half(0xC000), -2.0);
    assert_eq!(half(0x0001), (-24.0f32).exp2());
    assert_eq!(half(0x7BFF), 65504.0);
    assert!(half(0x7C01).is_nan());
}
