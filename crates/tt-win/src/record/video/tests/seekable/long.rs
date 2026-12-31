//! How long the last step takes for an hour of video.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use super::super::writer::{FORMAT, nv12};
use crate::record::read::Preview;
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::Sink;
use crate::record::video::seekable::make_seekable;
use crate::record::video::writer::{Format, Mp4Writer};

#[test]
#[ignore = "a measurement of some minutes: run alone, in release, with --nocapture"]
fn time_for_one_hour() {
    let _limit = super::super::time_limit(1500);
    let _runtime = Runtime::start().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("hour.mp4");
    let format = Format {
        sound: true,
        ..FORMAT
    };
    let mut writer = Mp4Writer::open(&path, &format, false).unwrap();
    let pictures: Vec<_> = (0..8)
        .map(|i| Arc::new(nv12(FORMAT.width, FORMAT.height, (i * 20 + 40, 128, 128))))
        .collect();
    let at = |i: u64| Duration::from_nanos(i * 1_000_000_000 / 30);
    for i in 0..3600 * 30u64 {
        let picture = &pictures[(i / 7 % 8) as usize];
        writer
            .picture(picture, at(i), at(i + 1) - at(i), i % 30 == 0)
            .unwrap();
        writer.sound(&[0; 3200], at(i)).unwrap();
        while writer.backlog() > 30 {
            thread::sleep(Duration::from_millis(1));
        }
    }
    writer.finish().unwrap();
    drop(writer);
    let size = std::fs::metadata(&path).unwrap().len();
    let started = Instant::now();
    make_seekable(&path);
    let took = started.elapsed();
    let index = std::fs::metadata(&path).unwrap().len() - size;
    let opened = Instant::now();
    let cancel = AtomicBool::new(false);
    let mut preview = Preview::open(&path, folder.path(), (320, 192), &cancel).unwrap();
    let info = preview.info().clone();
    let open = opened.elapsed();
    let jumped = Instant::now();
    let picture = preview.at(info.duration / 2, &cancel).unwrap();
    println!(
        "an hour: {} MB, made normal in {:.2} s, index {} KB, {} pictures, {:?} long; preview \
         open {:.1} s, jump to the middle {:.2} s at {:?}",
        size >> 20,
        took.as_secs_f64(),
        index >> 10,
        info.frames,
        info.duration,
        open.as_secs_f64(),
        jumped.elapsed().as_secs_f64(),
        picture.time,
    );
}
