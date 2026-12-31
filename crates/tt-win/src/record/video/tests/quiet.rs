//! A sound track that no sample reaches, with the real writer.

use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::read::read;
use super::writer::{FORMAT, nv12};
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::{Muxer, Picture};
use crate::record::video::writer::{Format, Mp4Writer};
use crate::record::video::{Recovery, recover};

/// A muxer over a file with a sound track, after `count` pictures a tenth of a second apart.
fn silent(path: &Path, hardware: bool, count: u32) -> Muxer {
    let format = Format {
        sound: true,
        ..FORMAT
    };
    let writer = Mp4Writer::open(path, &format, hardware).or_else(|_| {
        // a PC without a hardware encoder
        Mp4Writer::open(path, &format, false)
    });
    let mut muxer = Muxer::new(Box::new(writer.unwrap()));
    let picture = Arc::new(nv12(FORMAT.width, FORMAT.height, (100, 128, 128)));
    for i in 0..count {
        muxer
            .picture(Picture {
                nv12: Arc::clone(&picture),
                time: Duration::from_millis(100) * i,
            })
            .unwrap();
        // Much faster, and the encoder would seem to fall behind.
        thread::sleep(Duration::from_millis(20));
    }
    muxer
}

#[test]
fn a_recording_without_any_sound_opens() {
    let _limit = super::time_limit(40);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    for (hardware, count) in [(false, 1), (false, 20), (true, 1), (true, 20)] {
        let path = folder.path().join(format!("{hardware} {count}.mp4"));
        let end = Duration::from_millis(100) * count;
        silent(&path, hardware, count)
            .finish(end, Duration::from_millis(33))
            .unwrap();
        let video = read(&path);
        assert!(video.end.abs_diff(end) <= Duration::from_millis(40));
        assert!(video.sound_frames > 0);
    }
}

#[test]
fn a_killed_recording_without_any_sound_keeps_its_video() {
    let _limit = super::time_limit(40);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    for hardware in [false, true] {
        let part = folder.path().join(format!("{hardware}.mp4.part"));
        let muxer = silent(&part, hardware, 80);
        thread::sleep(Duration::from_millis(500));
        // dropped without `finish`, as far as the file goes like a killed process
        drop(muxer);
        let Recovery::Kept(path) = recover(&part).unwrap() else {
            panic!("nothing was kept");
        };
        let video = read(&path);
        println!("killed, hardware {hardware}: {:?} of 8 s", video.end);
        assert!(video.end >= Duration::from_secs(3), "{:?}", video.end);
    }
}
