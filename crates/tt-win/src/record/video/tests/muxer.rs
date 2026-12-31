//! Durations, key frames and leaving pictures out, with a fake file.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::record::video::muxer::{Muxer, Picture, Sink};

#[derive(Default)]
struct Log {
    /// Milliseconds: time and duration; then whether a key frame was asked for.
    pictures: RefCell<Vec<(u128, u128, bool)>>,
    backlog: Cell<u64>,
    closed: Cell<bool>,
    track: Cell<bool>,
    /// Milliseconds and samples per channel of the sound handed over.
    sounds: RefCell<Vec<(u128, usize)>>,
}

struct Fake(Rc<Log>);

impl Sink for Fake {
    fn picture(
        &mut self,
        _: &[u8],
        time: Duration,
        duration: Duration,
        key: bool,
    ) -> windows::core::Result<()> {
        let entry = (time.as_millis(), duration.as_millis(), key);
        self.0.pictures.borrow_mut().push(entry);
        Ok(())
    }

    fn sound(&mut self, samples: &[i16], time: Duration) -> windows::core::Result<()> {
        let entry = (time.as_millis(), samples.len() / 2);
        self.0.sounds.borrow_mut().push(entry);
        Ok(())
    }

    fn sound_track(&self) -> bool {
        self.0.track.get()
    }

    fn backlog(&self) -> u64 {
        self.0.backlog.get()
    }

    fn finish(&mut self) -> windows::core::Result<()> {
        self.0.closed.set(true);
        Ok(())
    }
}

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn at(time: u64) -> Picture {
    Picture {
        nv12: Arc::new(Vec::new()),
        time: ms(time),
    }
}

#[test]
fn pictures_last_until_the_next_one_the_pause_or_the_end() {
    let log = Rc::new(Log::default());
    let mut muxer = Muxer::new(Box::new(Fake(Rc::clone(&log))));
    muxer.picture(at(0)).unwrap();
    muxer.picture(at(500)).unwrap();
    muxer.picture(at(1100)).unwrap();
    muxer.cut(ms(1300)).unwrap();
    // made a moment after the resume: it starts where the last one ended
    muxer.picture(at(1320)).unwrap();
    muxer.finish(ms(2000), ms(33)).unwrap();
    assert_eq!(
        *log.pictures.borrow(),
        [
            (0, 500, true),
            (500, 600, false),
            (1100, 200, true),
            (1300, 700, true)
        ]
    );
    assert!(log.closed.get());
    assert_eq!((muxer.written, muxer.end), (4, ms(2000)));
}

#[test]
fn a_slow_encoder_loses_new_pictures_and_no_time() {
    let log = Rc::new(Log::default());
    let mut muxer = Muxer::new(Box::new(Fake(Rc::clone(&log))));
    muxer.picture(at(0)).unwrap();
    log.backlog.set(61);
    muxer.picture(at(33)).unwrap();
    muxer.picture(at(66)).unwrap();
    log.backlog.set(0);
    muxer.picture(at(100)).unwrap();
    muxer.finish(ms(100), ms(33)).unwrap();
    assert_eq!(muxer.dropped, 2);
    assert_eq!(*log.pictures.borrow(), [(0, 100, true), (100, 33, false)]);
}

#[test]
fn large_pictures_may_wait_less_often() {
    let log = Rc::new(Log::default());
    let mut muxer = Muxer::new(Box::new(Fake(Rc::clone(&log))));
    log.backlog.set(30);
    // 4096 x 2304: 30 of them would be 400 MB
    let large = Arc::new(vec![0; 4096 * 2304 * 3 / 2]);
    muxer
        .picture(Picture {
            nv12: large,
            time: ms(0),
        })
        .unwrap();
    assert_eq!(muxer.dropped, 1);
    muxer.picture(at(33)).unwrap();
    assert_eq!(muxer.dropped, 1);
}

#[test]
fn silence_fills_a_sound_track_that_stays_behind() {
    let log = Rc::new(Log::default());
    log.track.set(true);
    let mut muxer = Muxer::new(Box::new(Fake(Rc::clone(&log))));
    muxer.picture(at(0)).unwrap();
    // 2.5 s of video without sound: all but the last 2 s are filled
    muxer.picture(at(2500)).unwrap();
    assert_eq!(log.sounds.borrow().len(), 50);
    assert_eq!(log.sounds.borrow()[49], (490, 480));
    // sound that comes late loses what the silence covers
    muxer.sound(&[1; 960], ms(400)).unwrap();
    muxer.sound(&[1; 1920], ms(490)).unwrap();
    assert_eq!(log.sounds.borrow()[50..], [(500, 480)]);
}

#[test]
fn a_sound_track_without_sound_is_silent_to_the_end() {
    let log = Rc::new(Log::default());
    log.track.set(true);
    let mut muxer = Muxer::new(Box::new(Fake(Rc::clone(&log))));
    muxer.picture(at(0)).unwrap();
    muxer.finish(ms(100), ms(33)).unwrap();
    assert_eq!(log.sounds.borrow().len(), 10);
    assert!(log.closed.get());
}
