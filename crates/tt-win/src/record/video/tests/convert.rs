//! The graphics step on the software device (WARP), against the pure references.

use tt_core::capture::record::colour::yuv;
use tt_core::capture::record::plan::{Sizes, sizes};
use tt_core::capture::tone_map::tone_map;

use super::screen::{BLUE, RED, solid};
use super::writer::close;
use crate::record::video::convert::{Converter, Input};

/// Y, U and V of a pixel of an NV12 picture.
fn pixel(nv12: &[u8], (w, h): (u32, u32), x: u32, y: u32) -> (u8, u8, u8) {
    let chroma = (w * h + y / 2 * w + x / 2 * 2) as usize;
    (nv12[(y * w + x) as usize], nv12[chroma], nv12[chroma + 1])
}

#[test]
fn colours_come_out_as_the_reference_and_the_length_is_checked() {
    let _limit = super::time_limit(40);
    let sizes = sizes(101, 71).unwrap();
    assert_eq!(sizes.video, (100, 70));
    let mut converter = Converter::software(Input::Bgra8, sizes).unwrap();
    let picture = converter.convert(&solid(sizes.crop, RED), &[]).unwrap();
    assert_eq!(picture.len(), converter.length());
    for (x, y) in [(0, 0), (99, 0), (0, 69), (99, 69), (50, 35)] {
        close(pixel(&picture, sizes.video, x, y), yuv(255, 0, 0), 1);
    }
    assert!(converter.convert(&solid((101, 71), RED), &[]).is_err());
}

#[test]
fn a_picture_is_scaled_and_a_click_draws_a_ring() {
    let _limit = super::time_limit(40);
    let sizes = Sizes {
        crop: (256, 128),
        video: (128, 64),
    };
    let mut converter = Converter::software(Input::Bgra8, sizes).unwrap();
    let frame = solid((256, 128), BLUE);
    let picture = converter.convert(&frame, &[(128, 64)]).unwrap();
    let blue = yuv(0, 0, 255);
    close(pixel(&picture, sizes.video, 5, 5), blue, 1);
    // the centre stays, the rim 16 source pixels out is yellow
    close(pixel(&picture, sizes.video, 64, 32), blue, 1);
    assert!(pixel(&picture, sizes.video, 72, 32).0 > 150);
}

/// SR-08
#[test]
fn hdr_frames_are_tone_mapped_as_the_reference_does() {
    let _limit = super::time_limit(40);
    // Half floats: 0, 0.25, 0.5, 1, 2, 4, 12.5, -0.5 and 0.01.
    const VALUES: [u16; 9] = [
        0, 0x3400, 0x3800, 0x3C00, 0x4000, 0x4400, 0x4A40, 0xB800, 0x211F,
    ];
    let (width, height) = (128u32, 64u32);
    let mut data = Vec::new();
    for y in 0..height {
        for x in 0..width {
            // 2 x 2 blocks of one colour, so that chroma is exact.
            let n = (x / 2 + y / 2 * 64) as usize;
            let channels = [n % 9, n / 9 % 9, n / 81 % 9];
            for c in channels {
                data.extend(VALUES[c].to_le_bytes());
            }
            data.extend(0x3C00u16.to_le_bytes());
        }
    }
    let sizes = sizes(width, height).unwrap();
    for white in [1.0, 2.5] {
        let reference = tone_map(width, height, &data, white).unwrap();
        let input = Input::Float16 { sdr_white: white };
        let mut converter = Converter::software(input, sizes).unwrap();
        let picture = converter.convert(&data, &[]).unwrap();
        for y in (0..height).step_by(2) {
            for x in (0..width).step_by(2) {
                let at = ((y * width + x) * 4) as usize;
                let bgra = &reference.bgra()[at..at + 4];
                close(
                    pixel(&picture, sizes.video, x, y),
                    yuv(bgra[2], bgra[1], bgra[0]),
                    2,
                );
            }
        }
    }
}
