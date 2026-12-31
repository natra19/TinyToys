//! SR-01: what the sink writer is given comes back from the file.

use std::time::Duration;

use tt_core::capture::record::colour::yuv;

use super::read::read;
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::Sink;
use crate::record::video::writer::{Format, Mp4Writer};

pub(crate) const FORMAT: Format = Format {
    width: 320,
    height: 192,
    frame_rate: 30,
    bit_rate: 1_000_000,
    sound: false,
};

pub(crate) fn nv12(width: u32, height: u32, (y, u, v): (u8, u8, u8)) -> Vec<u8> {
    let pixels = (width * height) as usize;
    let mut data = vec![y; pixels];
    data.extend([u, v].repeat(pixels / 4));
    data
}

pub(super) fn close(found: (u8, u8, u8), wanted: (u8, u8, u8), within: u8) {
    let near = found.0.abs_diff(wanted.0) <= within
        && found.1.abs_diff(wanted.1) <= within
        && found.2.abs_diff(wanted.2) <= within;
    assert!(near, "{found:?} is not {wanted:?}");
}

fn round_trip(hardware: bool) {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.mp4");
    let ms = Duration::from_millis;
    let colours = [yuv(255, 0, 0), yuv(0, 0, 255)];
    let made_by_hardware;
    {
        let _runtime = Runtime::start().unwrap();
        let format = Format {
            sound: true,
            ..FORMAT
        };
        let mut writer = if hardware {
            Mp4Writer::create(&path, &format).unwrap()
        } else {
            Mp4Writer::open(&path, &format, false).unwrap()
        };
        // Uneven times: a variable frame rate.
        for (i, time) in [0, 100, 200, 700, 1200, 1300].into_iter().enumerate() {
            let until = [100, 200, 700, 1200, 1300, 2000][i];
            let picture = nv12(320, 192, colours[usize::from(time >= 700)]);
            writer
                .picture(&picture, ms(time), ms(until - time), i == 0)
                .unwrap();
            // Written as fast as this, a hardware encoder would seem to fall behind.
            std::thread::sleep(ms(100));
        }
        for block in 0..200u64 {
            writer.sound(&[1000i16; 960], ms(block * 10)).unwrap();
        }
        made_by_hardware = writer.hardware();
        writer.finish().unwrap();
    }
    let video = read(&path);
    assert_eq!(video.size, (320, 192));
    let times: Vec<_> = video.times.iter().map(|t| t.as_millis()).collect();
    let wanted = [0, 100, 200, 700, 1200, 1300];
    // A hardware encoder is fed at a constant rate: more frames, the same changes.
    for time in wanted {
        assert!(times.iter().any(|&t| t.abs_diff(time) <= 1), "{times:?}");
    }
    if !made_by_hardware {
        assert_eq!(times, wanted);
    }
    assert!(video.end.abs_diff(ms(2000)) <= ms(2), "{:?}", video.end);
    close(video.pixel(0, 160, 96), colours[0], 3);
    close(video.pixel(video.at(ms(1500)), 10, 180), colours[1], 3);
    // AAC pads to whole blocks of 1024.
    assert!(
        (94_000..=100_000).contains(&video.sound_frames),
        "{}",
        video.sound_frames
    );
}

/// SR-01
#[test]
fn a_file_of_the_software_encoder_has_exactly_what_was_written() {
    let _limit = super::time_limit(40);
    round_trip(false);
}

/// SR-01 with the hardware encoder where this PC has one.
#[test]
fn a_file_of_the_preferred_encoder_has_what_was_written() {
    let _limit = super::time_limit(40);
    round_trip(true);
}
