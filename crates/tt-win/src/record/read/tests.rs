//! Generated files, read back and trimmed; SR-07.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::thread;
use std::time::Duration;

use tt_core::capture::record::colour::yuv;

use super::*;
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::Sink;
use crate::record::video::tests::time_limit;
use crate::record::video::tests::writer::{FORMAT, nv12};
use crate::record::video::writer::{Format, Mp4Writer};

mod edges;
mod measure;
mod pixels;
mod preview;
mod trim;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// One colour for each half second.
const COLOURS: [(u8, u8, u8); 6] = [
    (220, 0, 0),
    (0, 200, 0),
    (0, 0, 220),
    (200, 200, 0),
    (0, 200, 200),
    (120, 120, 120),
];
/// Pictures a second, and in all.
const RATE: u64 = 10;
const FRAMES: u64 = 30;

fn colour_at(time: Duration) -> (u8, u8, u8) {
    COLOURS[(time.as_millis() / 500) as usize % COLOURS.len()]
}

/// Three seconds at 10 a second with a key frame every second, as the recorder writes them,
/// with a tone when `sound`.
fn recording(folder: &Path, sound: bool) -> PathBuf {
    recording_with(folder, if sound { FRAMES } else { 0 })
}

/// The same with a tone for the first `sounding` pictures; no sound track when zero.
fn recording_with(folder: &Path, sounding: u64) -> PathBuf {
    let path = folder.join("Recording a.mp4");
    let _runtime = Runtime::start().unwrap();
    let sound = sounding > 0;
    let format = Format { sound, ..FORMAT };
    let mut writer = Mp4Writer::open(&path, &format, false).unwrap();
    for i in 0..FRAMES {
        let time = ms(i * 1000 / RATE);
        let (r, g, b) = colour_at(time);
        let picture = nv12(FORMAT.width, FORMAT.height, yuv(r, g, b));
        writer
            .picture(&picture, time, ms(1000 / RATE), i % RATE == 0)
            .unwrap();
        // As a recording does, not faster than the encoder: a key frame is asked of the
        // picture that is being encoded at that moment.
        thread::sleep(ms(5));
        while writer.backlog() > 1 {
            thread::sleep(ms(1));
        }
        thread::sleep(ms(5));
        if i < sounding {
            for block in 0..10 {
                let tone: Vec<i16> = (0..960i16).map(|s| (s / 2 % 48 - 24) * 300).collect();
                writer.sound(&tone, time + ms(block * 10)).unwrap();
            }
        }
    }
    writer.finish().unwrap();
    path
}

/// The colour in the middle of a picture.
fn middle(picture: &Picture) -> (u8, u8, u8) {
    pixel(picture, picture.width / 2, picture.height / 2)
}

fn pixel(picture: &Picture, x: u32, y: u32) -> (u8, u8, u8) {
    let at = ((y * picture.width + x) * 4) as usize;
    (picture.rgba[at], picture.rgba[at + 1], picture.rgba[at + 2])
}

#[track_caller]
fn near(found: (u8, u8, u8), wanted: (u8, u8, u8)) {
    let close = found.0.abs_diff(wanted.0) <= 8
        && found.1.abs_diff(wanted.1) <= 8
        && found.2.abs_diff(wanted.2) <= 8;
    assert!(close, "{found:?} is not {wanted:?}");
}

/// Where previews put their copies in these tests; each is gone with its preview.
fn temp() -> PathBuf {
    std::env::temp_dir().join("tinytoys-test-preview")
}

fn go() -> AtomicBool {
    AtomicBool::new(false)
}
