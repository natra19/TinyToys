//! SR-06 on generated pictures, encoded and decoded again.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc;
use std::time::Duration;

use tt_core::capture::record::stop::{Limits, StopReason};
use tt_core::capture::temp_names::is_temp_file;

use super::sink::GifSink;
use super::*;
use crate::record::video::muxer::Sink;
use crate::record::video::tests::screen::{BLUE, RED, Screen};
use crate::record::video::tests::time_limit;
use crate::record::video::{GifOutcome, Recorder};

mod measure;
mod recorder;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// A BGRA picture with a white square whose left edge is at `square`.
fn picture(width: u32, height: u32, square: u32) -> Vec<u8> {
    let mut data = [200, 100, 50, 255].repeat((width * height) as usize);
    for y in 8..24.min(height) {
        let at = ((y * width + square) * 4) as usize;
        data[at..at + 16 * 4].fill(255);
    }
    data
}

/// The canvas after each frame of a GIF, as RGB, with the delays.
struct Decoded {
    size: (u32, u32),
    frames: Vec<(Vec<u8>, u16)>,
    /// Width and height of each frame's rectangle.
    drawn: Vec<(u16, u16)>,
}

impl Decoded {
    fn read(path: &Path) -> Self {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(File::open(path).unwrap()).unwrap();
        let (width, height) = (u32::from(decoder.width()), u32::from(decoder.height()));
        let mut canvas = vec![0; (width * height * 3) as usize];
        let (mut frames, mut drawn) = (Vec::new(), Vec::new());
        while let Some(frame) = decoder.read_next_frame().unwrap() {
            for (i, pixel) in frame.buffer.as_chunks::<4>().0.iter().enumerate() {
                if pixel[3] == 0 {
                    continue;
                }
                let x = u32::from(frame.left) + i as u32 % u32::from(frame.width);
                let y = u32::from(frame.top) + i as u32 / u32::from(frame.width);
                let at = ((y * width + x) * 3) as usize;
                canvas[at..at + 3].copy_from_slice(&pixel[..3]);
            }
            drawn.push((frame.width, frame.height));
            frames.push((canvas.clone(), frame.delay));
        }
        Self {
            size: (width, height),
            frames,
            drawn,
        }
    }

    fn pixel(&self, frame: usize, x: u32, y: u32) -> [u8; 3] {
        let at = ((y * self.size.0 + x) * 3) as usize;
        std::array::from_fn(|i| self.frames[frame].0[at + i])
    }

    fn delays(&self) -> Vec<u16> {
        self.frames.iter().map(|f| f.1).collect()
    }
}

/// Feeds a sink and returns what it stored.
fn store(folder: &Path, size: (u32, u32), pictures: &[(u64, u64, u32)]) -> GifFrames {
    let path = folder.join(".tinytoys-gif-test.frames");
    let mut sink = GifSink::create(&path, size).unwrap();
    for &(from, until, square) in pictures {
        let data = picture(size.0, size.1, square);
        sink.picture(&data, ms(from), ms(until - from), false)
            .unwrap();
    }
    sink.finish().unwrap();
    GifFrames::new(path)
}

fn encode(frames: GifFrames, folder: &Path) -> PathBuf {
    let part = part_path(folder, "Recording x.gif").unwrap();
    let mut seen = Vec::new();
    let path = frames
        .encode(&part, "Recording x.gif", &AtomicBool::new(false), |p| {
            seen.push(p)
        })
        .unwrap();
    assert!(!part.exists());
    assert_eq!(seen.last(), Some(&1.0));
    assert!(seen.is_sorted(), "{seen:?}");
    path
}

fn files(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    let mut names: Vec<_> = entries
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn pictures_come_back_scaled_with_their_times() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    // two equal ones in the middle
    let shown = [
        (0, 67, 0),
        (67, 133, 100),
        (133, 500, 100),
        (500, 567, 200),
        (567, 2000, 300),
    ];
    let frames = store(folder.path(), (1920, 200), &shown);
    let path = encode(frames, folder.path());
    let gif = Decoded::read(&path);
    assert_eq!(gif.size, (960, 100));
    assert_eq!(gif.delays(), [7, 43, 7, 143]);
    // only what changed is stored: the square's old and new place
    assert_eq!(gif.drawn[0], (960, 100));
    assert_eq!(gif.drawn[1], (58, 8));
    for (frame, square) in [(0, 0), (1, 50), (2, 100), (3, 150)] {
        assert_eq!(gif.pixel(frame, square + 3, 6), [255, 255, 255]);
        assert_eq!(gif.pixel(frame, square + 30, 6), [50, 100, 200]);
    }
    assert_eq!(files(folder.path()), ["Recording x.gif"]);
}

#[test]
fn thirty_seconds_at_fifteen_a_second_is_the_most() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let step = 1_000_000u64 / 15;
    // 31 s of pictures, each different from the one before
    let path = folder.path().join(".tinytoys-gif-long.frames");
    let mut sink = GifSink::create(&path, (64, 64)).unwrap();
    for i in 0..465u64 {
        let data = picture(64, 64, (i % 40) as u32);
        let time = Duration::from_micros(i * step);
        sink.picture(&data, time, Duration::from_micros(step), false)
            .unwrap();
    }
    sink.finish().unwrap();
    let gif = Decoded::read(&encode(GifFrames::new(path), folder.path()));
    assert_eq!(gif.frames.len(), 450);
    // the rounding does not add up
    let total: u32 = gif.delays().iter().map(|&d| u32::from(d)).sum();
    assert_eq!(total, 3000);
    assert!(gif.delays().iter().all(|&d| d == 6 || d == 7));
}

#[test]
fn a_picture_too_short_to_show_gives_its_time_to_the_next() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let shown = [(0, 100, 0), (100, 101, 40), (101, 300, 20), (300, 301, 40)];
    let gif = Decoded::read(&encode(
        store(folder.path(), (64, 64), &shown),
        folder.path(),
    ));
    assert_eq!(gif.delays(), [10, 20, 2]);
    assert_eq!(gif.pixel(1, 23, 12), [255, 255, 255]);
}

#[test]
fn many_colours_are_still_close() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join(".tinytoys-gif-photo.frames");
    let data: Vec<u8> = (0..200 * 200u32)
        .flat_map(|i| [(i % 200) as u8, (i / 200) as u8, 90, 255])
        .collect();
    let mut sink = GifSink::create(&path, (200, 200)).unwrap();
    sink.picture(&data, ms(0), ms(500), false).unwrap();
    sink.finish().unwrap();
    let gif = Decoded::read(&encode(GifFrames::new(path), folder.path()));
    assert_eq!(gif.delays(), [50]);
    for (x, y) in [(0, 0), (100, 50), (199, 199), (13, 177)] {
        let got = gif.pixel(0, x, y);
        for (got, wanted) in got.into_iter().zip([90, y as u8, x as u8]) {
            assert!(got.abs_diff(wanted) <= 12, "{got} {wanted} at {x} {y}");
        }
    }
}

#[test]
fn cancel_and_failures_leave_no_file() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let shown = [(0, 100, 0), (100, 200, 20), (200, 300, 40)];
    let cancel = AtomicBool::new(false);
    let frames = store(folder.path(), (64, 64), &shown);
    let part = folder.path().join("a.gif.part");
    let result = frames.encode(&part, "a.gif", &cancel, |_| cancel.store(true, SeqCst));
    let failure = result.unwrap_err();
    assert!(matches!(failure.error, GifError::Cancelled), "{failure:?}");
    assert!(failure.frames.is_none());
    assert!(files(folder.path()).is_empty());

    // nothing recorded
    let frames = store(folder.path(), (64, 64), &[]);
    cancel.store(false, SeqCst);
    let result = frames.encode(&part, "a.gif", &cancel, |_| {});
    let failure = result.unwrap_err();
    assert!(matches!(failure.error, GifError::Empty), "{failure:?}");
    assert!(failure.frames.is_none());
    assert!(files(folder.path()).is_empty());

    // the part file is somebody else's
    std::fs::write(&part, "mine").unwrap();
    let frames = store(folder.path(), (64, 64), &shown);
    let failure = frames.encode(&part, "a.gif", &cancel, |_| {}).unwrap_err();
    assert!(matches!(failure.error, GifError::Io(_)), "{failure:?}");
    assert_eq!(std::fs::read_to_string(&part).unwrap(), "mine");
    assert_eq!(
        files(folder.path()),
        [".tinytoys-gif-test.frames", "a.gif.part"]
    );
    drop(failure);
    assert_eq!(files(folder.path()), ["a.gif.part"]);
}

#[test]
fn a_taken_name_is_not_overwritten_and_dropping_deletes() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("Recording x.gif"), "old").unwrap();
    let path = encode(
        store(folder.path(), (64, 64), &[(0, 100, 0)]),
        folder.path(),
    );
    assert_eq!(path.file_name().unwrap(), "Recording x (2).gif");
    drop(store(folder.path(), (64, 64), &[(0, 100, 0)]));
    assert_eq!(
        files(folder.path()),
        ["Recording x (2).gif", "Recording x.gif"]
    );
}

#[test]
fn a_cut_off_temporary_file_is_read_up_to_there() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let shown = [(0, 100, 0), (100, 200, 20), (200, 300, 40)];
    let frames = store(folder.path(), (64, 64), &shown);
    let bytes = std::fs::read(&frames.path).unwrap();
    std::fs::write(&frames.path, &bytes[..bytes.len() - 5]).unwrap();
    let gif = Decoded::read(&encode(frames, folder.path()));
    assert_eq!(gif.frames.len(), 2);
}

#[test]
fn a_full_disk_is_told_apart() {
    let full = || std::io::Error::from_raw_os_error(112);
    // while recording: the reason the recorder reports
    let code = windows::core::Error::from(full()).code().0;
    assert_eq!(
        tt_core::capture::record::stop::write_failure(code),
        StopReason::DiskFull
    );
    assert!(matches!(GifError::from(full()), GifError::DiskFull));
}

#[test]
fn a_failed_encode_or_publish_keeps_the_pictures_for_another_try() {
    let _limit = time_limit(60);
    let folder = tempfile::tempdir().unwrap();
    let frames = store(folder.path(), (64, 64), &[(0, 100, 0), (100, 200, 20)]);
    let never = AtomicBool::new(false);
    // the folder is not there
    let gone = folder.path().join("gone").join("a.gif.part");
    let failure = frames.encode(&gone, "a.gif", &never, |_| {}).unwrap_err();
    assert!(matches!(failure.error, GifError::Io(_)), "{failure:?}");
    // encoded, but it cannot be moved into place
    let part = folder.path().join("a.gif.part");
    let failure = failure
        .frames
        .unwrap()
        .encode(&part, "no/such/a.gif", &never, |_| {})
        .unwrap_err();
    assert!(!part.exists());
    let path = encode(failure.frames.unwrap(), folder.path());
    assert_eq!(Decoded::read(&path).frames.len(), 2);
    assert_eq!(files(folder.path()), ["Recording x.gif"]);
}

#[test]
fn the_drive_of_the_pictures_counts_as_much_as_that_of_the_gif() {
    use crate::record::video::output::least_free;
    let (part, folder) = (Path::new("c/temp/x.frames"), Path::new("d/videos"));
    let free = |temp, videos| {
        least_free(part, folder, move |asked| {
            if asked == Path::new("c/temp") {
                temp
            } else {
                videos
            }
        })
    };
    assert_eq!(free(Some(1), Some(9)), Some(1));
    assert_eq!(free(Some(9), Some(1)), Some(1));
    assert_eq!(free(None, Some(3)), Some(3));
    assert_eq!(free(None, None), None);
}
