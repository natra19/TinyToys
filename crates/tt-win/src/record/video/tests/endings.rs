//! The ways a recording ends badly: nothing may be lost, and nobody may wait for ever.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use tt_core::capture::record::stop::{Limits, StopReason};

use super::pipeline::{FillsUp, boxed, ms, plan, real, saved, settings, start};
use super::screen::{Screen, Still};
use crate::grab::GrabError;
use crate::record::video::convert::{Converter, Input};
use crate::record::video::feed::Feed;
use crate::record::video::muxer::Sink;
use crate::record::video::recorder::{Recorder, STALL};
use crate::record::video::writer::{Format, Mp4Writer};
use crate::record::video::{Kept, Recovery, recover};

/// A file of complete boxes whose writes or closing take as long as told.
struct Slow {
    file: File,
    write: Option<Receiver<()>>,
    close: Duration,
}

impl Slow {
    fn open(path: &Path, write: Option<Receiver<()>>, close: Duration) -> Box<dyn Sink> {
        let mut file = File::create_new(path).unwrap();
        file.write_all(&boxed(b"moov")).unwrap();
        Box::new(Self { file, write, close })
    }
}

impl Sink for Slow {
    fn picture(
        &mut self,
        _: &[u8],
        _: Duration,
        _: Duration,
        _: bool,
    ) -> windows::core::Result<()> {
        if let Some(held) = self.write.take() {
            let _ = held.recv_timeout(ms(20_000));
        }
        self.file.write_all(&boxed(b"moof")).unwrap();
        self.file.write_all(&boxed(b"mdat")).unwrap();
        Ok(())
    }

    fn sound(&mut self, _: &[i16], _: Duration) -> windows::core::Result<()> {
        Ok(())
    }

    fn backlog(&self) -> u64 {
        0
    }

    fn finish(&mut self) -> windows::core::Result<()> {
        thread::sleep(self.close);
        Ok(())
    }
}

fn screen() -> Screen {
    Screen::new((400, 240), ms(2000))
}

#[test]
fn a_slow_close_reports_the_real_result_once() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let (recorder, outcome) = start(
        settings(folder.path(), Limits::default()),
        screen(),
        |path, _| Ok((Slow::open(path, None, STALL + ms(1500)), false)),
    );
    let controller = recorder.controller();
    thread::sleep(ms(100));
    // not done in time: `finish` says so instead of claiming success
    assert!(!recorder.finish(StopReason::User, STALL + ms(500)));
    assert!(controller.status().saving_slowly);
    let result = outcome.recv_timeout(ms(10_000)).unwrap();
    assert_eq!(result.reason, StopReason::User);
    saved(&result);
    assert!(outcome.recv_timeout(ms(200)).is_err());
}

#[test]
fn a_hung_write_ends_the_capture_and_blocks_nobody() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let (release, held) = mpsc::channel();
    let (recorder, outcome) = start(
        settings(folder.path(), Limits::default()),
        screen(),
        move |path, _| Ok((Slow::open(path, Some(held), Duration::ZERO), false)),
    );
    let controller = recorder.controller();
    thread::sleep(STALL + ms(800));
    assert!(controller.status().saving_slowly);
    let asked = Instant::now();
    assert!(!recorder.finish(StopReason::User, ms(500)));
    assert!(asked.elapsed() < ms(2000));
    drop(release);
    let result = outcome.recv_timeout(ms(10_000)).unwrap();
    assert_eq!(result.reason, StopReason::Failed);
    saved(&result);
}

/// The screen, then a call into the graphics driver that does not return.
struct Stuck {
    screen: Screen,
    frames: u32,
    held: Receiver<()>,
}

impl Feed for Stuck {
    type Shot = Still;

    fn next(&mut self, timeout: Duration) -> Result<Option<Still>, GrabError> {
        if self.frames == 0 {
            let _ = self.held.recv_timeout(ms(30_000));
        }
        self.frames = self.frames.saturating_sub(1);
        self.screen.next(timeout)
    }
}

#[test]
fn a_hung_capture_does_not_hang_finish_or_start() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    // after three frames, and at the very first one
    for frames in [3, 0] {
        let (release, held) = mpsc::channel();
        let (ended, outcome) = mpsc::channel();
        let asked = Instant::now();
        let started = Recorder::launch(
            settings(folder.path(), Limits::default()),
            plan(),
            move |sizes| {
                let feed = Stuck {
                    screen: screen(),
                    frames,
                    held,
                };
                Ok((feed, Converter::software(Input::Bgra8, sizes)?, false))
            },
            real,
            Box::new(move |result| ended.send(result).unwrap()),
        );
        if frames == 0 {
            assert!(started.is_err());
        } else {
            let result = outcome.recv_timeout(STALL + ms(5000)).unwrap();
            assert_eq!(result.reason, StopReason::Failed);
            saved(&result);
            assert!(started.unwrap().finish(StopReason::User, ms(2000)));
        }
        assert!(asked.elapsed() < STALL + ms(8000), "{:?}", asked.elapsed());
        drop(release);
    }
}

#[test]
fn discard_holds_when_the_recording_is_already_ending() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let mut changing = screen();
    changing.resized = Some(ms(100));
    let (recorder, outcome) = start(
        settings(folder.path(), Limits::default()),
        changing,
        |path, _| Ok((Slow::open(path, None, ms(1000)), false)),
    );
    // the capture has ended by itself; the file is still being closed
    thread::sleep(ms(500));
    recorder.controller().stop(StopReason::Discard);
    let result = outcome.recv_timeout(ms(10_000)).unwrap();
    assert_eq!(
        (result.reason, result.kept),
        (StopReason::Discard, Kept::Nothing)
    );
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn a_start_that_waited_too_long_for_the_file_leaves_nothing_running() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let started = Recorder::launch(
        settings(folder.path(), Limits::default()),
        plan(),
        |_| Err::<(Screen, Converter, bool), _>(GrabError::Unsupported),
        |path: &Path, format: &Format| {
            thread::sleep(STALL + ms(500));
            let writer = Mp4Writer::open(path, format, false)?;
            Ok((Box::new(writer) as Box<dyn Sink>, false))
        },
        Box::new(|_| panic!("nobody to tell")),
    );
    assert!(started.is_err());
    let deadline = Instant::now() + ms(6000);
    thread::sleep(ms(1000));
    while std::fs::read_dir(folder.path()).unwrap().count() > 0 && Instant::now() < deadline {
        thread::sleep(ms(100));
    }
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

#[test]
fn pause_takes_hold_at_once_and_a_poisoned_lock_still_reports() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let (recorder, outcome) = start(settings(folder.path(), Limits::default()), screen(), real);
    assert!(recorder.part_path().exists());
    assert_eq!(recorder.frame_rate(), 30);
    let controller = recorder.controller();
    thread::sleep(ms(100));
    controller.pause();
    // no waiting for the capture thread
    assert!(controller.status().paused);
    controller.resume();
    assert!(!controller.status().paused);
    controller.poison_timeline();
    assert!(recorder.finish(StopReason::User, ms(5000)));
    saved(&outcome.recv_timeout(ms(1000)).unwrap());
}

#[test]
fn a_file_that_cannot_be_read_or_understood_is_left_alone() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let part = folder.path().join("Recording z.mp4.part");
    let bytes = [boxed(b"moov"), boxed(b"moof"), boxed(b"mdat")].concat();
    std::fs::write(&part, &bytes).unwrap();
    {
        // reads of another handle fail while the file is locked
        let locked = File::open(&part).unwrap();
        locked.lock().unwrap();
        assert!(recover(&part).is_err());
    }
    assert_eq!(std::fs::read(&part).unwrap(), bytes);
    std::fs::write(&part, [7u8; 64]).unwrap();
    assert_eq!(recover(&part).unwrap(), Recovery::Unclear);
    assert_eq!(std::fs::read(&part).unwrap(), [7u8; 64]);
}

/// The same when the recorder itself cannot close the file.
#[test]
fn an_unclear_part_is_kept_after_a_failed_recording() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let (recorder, outcome) = start(
        settings(folder.path(), Limits::default()),
        screen(),
        |path, _| {
            let mut file = File::create_new(path).unwrap();
            file.write_all(&[7; 64]).unwrap();
            Ok((Box::new(FillsUp { file, left: 0 }) as Box<dyn Sink>, false))
        },
    );
    let result = outcome.recv_timeout(ms(5000)).unwrap();
    assert!(
        matches!(result.kept, Kept::Part(ref path) if path.exists()),
        "{:?}",
        result.kept
    );
    drop(recorder);
}
