//! A finished recording is a normal MP4: the same samples as the fragmented file, found by
//! seeking too, with tables an independent parser agrees with.

mod boxes;
mod crash;
mod long;

use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use tt_core::capture::record::stop::{Limits, StopReason};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::{GUID, PCWSTR};

use super::pipeline::{ms, real, saved, settings, start};
use super::screen::Screen;
use super::writer::{FORMAT, nv12};
use crate::record::read::Preview;
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::{Muxer, Picture};
use crate::record::video::seekable::make_seekable;
use crate::record::video::writer::{Format, Mp4Writer};

/// What to record.
#[derive(Clone, Copy)]
pub(super) struct Take {
    pub(super) sound: bool,
    pub(super) hardware: bool,
    pub(super) pictures: u32,
    /// A pause after this picture.
    pub(super) pause: Option<u32>,
}

pub(super) const TAKE: Take = Take {
    sound: true,
    hardware: false,
    pictures: 90,
    pause: None,
};

/// A finished fragmented file at 30 pictures a second, each with its own shade. Needs a
/// runtime on this thread.
pub(super) fn record(folder: &Path, name: &str, take: Take) -> PathBuf {
    let path = folder.join(name);
    let format = Format {
        sound: take.sound,
        ..FORMAT
    };
    let writer = if take.hardware {
        Mp4Writer::create(&path, &format).unwrap()
    } else {
        Mp4Writer::open(&path, &format, false).unwrap()
    };
    let mut muxer = Muxer::new(Box::new(writer));
    let at = |i: u32| Duration::from_nanos(u64::from(i) * 1_000_000_000 / 30);
    let mut paused = Duration::ZERO;
    for i in 0..take.pictures {
        let shade = (i * 3 % 200) as u8 + 20;
        let time = at(i) - paused;
        muxer
            .picture(Picture {
                nv12: Arc::new(nv12(FORMAT.width, FORMAT.height, (shade, 128, 128))),
                time,
            })
            .unwrap();
        if take.sound {
            for block in 0..3 {
                let level = (i % 30) as i16 * 200;
                muxer
                    .sound(&[level; 960], time + Duration::from_millis(10) * block)
                    .unwrap();
            }
        }
        if take.pause == Some(i) {
            muxer.cut(at(i + 1)).unwrap();
            paused = Duration::from_millis(5);
        }
        // Much faster, and a hardware encoder would seem to fall behind.
        thread::sleep(Duration::from_millis(if take.hardware { 20 } else { 2 }));
    }
    muxer
        .finish(at(take.pictures) - paused, Duration::from_millis(33))
        .unwrap();
    path
}

/// An encoded sample as the source reader gives it.
#[derive(PartialEq, Eq)]
pub(super) struct Encoded {
    pub(super) time: i64,
    pub(super) length: i64,
    pub(super) clean: bool,
    pub(super) bytes: Vec<u8>,
}

impl std::fmt::Debug for Encoded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.bytes.len();
        write!(f, "({} +{} {n} B)", self.time, self.length)
    }
}

pub(super) fn reader(path: &Path) -> windows::core::Result<IMFSourceReader> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);
    // SAFETY: a terminated path.
    unsafe { MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None) }
}

/// The next encoded sample of a stream.
pub(super) fn next(reader: &IMFSourceReader, stream: u32) -> Option<Encoded> {
    for _ in 0..100 {
        let (mut flags, mut time, mut sample) = (0, 0, None);
        // SAFETY: valid out pointers. A locked buffer holds `length` bytes until `Unlock`.
        unsafe {
            reader
                .ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    Some(&mut time),
                    Some(&mut sample),
                )
                .unwrap();
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().unwrap();
                let (mut data, mut length) = (std::ptr::null_mut(), 0);
                buffer.Lock(&mut data, None, Some(&mut length)).unwrap();
                let bytes = std::slice::from_raw_parts(data, length as usize).to_vec();
                buffer.Unlock().unwrap();
                return Some(Encoded {
                    time,
                    length: sample.GetSampleDuration().unwrap_or(0),
                    clean: sample
                        .GetUINT32(&MFSampleExtension_CleanPoint)
                        .is_ok_and(|c| c != 0),
                    bytes,
                });
            }
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            return None;
        }
    }
    panic!("no sample and no end");
}

/// Every sample of every stream, read in order: pictures first, then sound if there is any.
pub(super) fn streams(path: &Path) -> Vec<Vec<Encoded>> {
    let reader = reader(path).unwrap();
    [
        MF_SOURCE_READER_FIRST_VIDEO_STREAM,
        MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    ]
    .iter()
    .map(|stream| stream.0 as u32)
    // SAFETY: a live reader; a stream that is not there fails.
    .filter(|&stream| unsafe { reader.GetNativeMediaType(stream, 0) }.is_ok())
    .map(|stream| std::iter::from_fn(|| next(&reader, stream)).collect())
    .collect()
}

/// What a sample shows or sounds: for H.264 with start codes only the slices, since the two
/// sources put the parameter sets in front of different pictures.
pub(super) fn content(bytes: &[u8]) -> Vec<u8> {
    if !bytes.starts_with(&[0, 0, 0, 1]) {
        return bytes.to_vec();
    }
    let starts: Vec<usize> = (0..bytes.len().saturating_sub(3))
        .filter(|&i| bytes[i..i + 3] == [0, 0, 1])
        .map(|i| i + 3)
        .collect();
    let mut slices = Vec::new();
    for (n, &from) in starts.iter().enumerate() {
        let to = starts.get(n + 1).map_or(bytes.len(), |&next| next - 3);
        if matches!(bytes[from] & 0x1F, 1..=5) {
            let unit = &bytes[from..to];
            let zeros = unit.iter().rev().take_while(|&&b| b == 0).count();
            slices.extend(&unit[..unit.len() - zeros]);
        }
    }
    slices
}

/// After a jump the pictures are those read in order, from a key frame at or before the place.
fn jumps_land_right(path: &Path, pictures: &[Encoded]) {
    let end = pictures.last().map_or(0, |p| p.time + p.length);
    let video = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    for share in [7, 2, 9, 4, 1, 8] {
        let to = end * share / 10;
        let reader = reader(path).unwrap();
        let position = PROPVARIANT::from(to);
        // SAFETY: the zero id means units of 100 ns.
        unsafe { reader.SetCurrentPosition(&GUID::zeroed(), &position) }.unwrap();
        let found = next(&reader, video).unwrap();
        let same = pictures
            .iter()
            .find(|p| content(&p.bytes) == content(&found.bytes));
        let same = same.expect("a picture that reading in order gave");
        assert_eq!(found.time, same.time, "a wrong label after a jump to {to}");
        // Windows starts at a key frame; not after the place, and not much before it.
        assert!(
            found.time <= to && found.time >= to - 25_000_000,
            "{to} {found:?}"
        );
    }
}

/// The preview decodes the file itself, and jumps in it show what playing through shows.
fn previews_without_a_copy(path: &Path, folder: &Path) {
    let temp = folder.join("temp");
    let cancel = AtomicBool::new(false);
    let mut preview = Preview::open(path, &temp, (320, 192), &cancel).unwrap();
    assert!(!temp.exists(), "a copy was made");
    let mut played = vec![preview.at(Duration::ZERO, &cancel).unwrap()];
    while let Some(picture) = preview.next(&cancel).unwrap() {
        played.push(picture);
    }
    for share in [7, 2, 9, 0, 5] {
        let wanted = &played[played.len() * share / 10];
        let found = preview.at(wanted.time, &cancel).unwrap();
        assert_eq!(found.time, wanted.time);
        assert!(
            found.rgba == wanted.rgba,
            "another picture at {:?}",
            found.time
        );
    }
}

fn check(take: Take) {
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fragmented = record(folder.path(), "a.mp4", take);
    let normal = folder.path().join("b.mp4");
    std::fs::copy(&fragmented, &normal).unwrap();
    make_seekable(&normal);

    let before = streams(&fragmented);
    let after = streams(&normal);
    assert_eq!(before.len(), 1 + usize::from(take.sound));
    for (before, after) in before.iter().zip(&after) {
        assert_eq!(before.len(), after.len());
        for (i, (a, b)) in before.iter().zip(after).enumerate() {
            assert!(content(&a.bytes) == content(&b.bytes), "sample {i}");
            // Windows rounds the times of the fragments, by less than 0.1 ms.
            assert!(a.time.abs_diff(b.time) <= 10_000, "sample {i}: {a:?} {b:?}");
            assert!(
                a.length.abs_diff(b.length) <= 10_000,
                "sample {i}: {a:?} {b:?}"
            );
        }
    }
    boxes::check(&normal, &after);
    jumps_land_right(&normal, &after[0]);
    previews_without_a_copy(&normal, folder.path());
    // a second time changes nothing
    let bytes = std::fs::read(&normal).unwrap();
    make_seekable(&normal);
    assert!(std::fs::read(&normal).unwrap() == bytes);
}

#[test]
fn a_finished_file_with_sound_becomes_normal() {
    let _limit = super::time_limit(60);
    check(TAKE);
}

#[test]
fn a_finished_file_without_sound_and_with_a_pause_becomes_normal() {
    let _limit = super::time_limit(60);
    check(Take {
        sound: false,
        pause: Some(40),
        ..TAKE
    });
}

#[test]
fn a_paused_file_with_sound_becomes_normal() {
    let _limit = super::time_limit(60);
    check(Take {
        pause: Some(40),
        ..TAKE
    });
}

#[test]
fn one_picture_is_enough() {
    let _limit = super::time_limit(60);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    for sound in [false, true] {
        let take = Take {
            sound,
            pictures: 1,
            ..TAKE
        };
        let path = record(folder.path(), &format!("{sound}.mp4"), take);
        let before = streams(&path);
        make_seekable(&path);
        let after = streams(&path);
        assert_eq!(before[0], after[0]);
        boxes::check(&path, &after);
    }
}

#[test]
#[ignore = "needs a hardware encoder; run alone"]
fn a_file_of_the_hardware_encoder_becomes_normal() {
    let _limit = super::time_limit(90);
    check(Take {
        hardware: true,
        pause: Some(40),
        ..TAKE
    });
}

#[test]
fn the_recorder_saves_a_normal_file() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let screen = Screen::new((400, 240), ms(1500));
    let (recorder, outcome) = start(settings(folder.path(), Limits::default()), screen, real);
    thread::sleep(ms(1500));
    assert!(recorder.finish(StopReason::User, ms(5000)));
    let outcome = outcome.recv_timeout(ms(100)).unwrap();
    let path = saved(&outcome);
    let _runtime = Runtime::start().unwrap();
    boxes::check(path, &streams(path));
}
