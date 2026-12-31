//! Both threads with a generated screen: stills, pauses, ends and failures.

use std::fs::File;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use tt_core::capture::record::colour::yuv;
use tt_core::capture::record::stop::{Limits, StopReason};
use tt_core::capture::{Point, Rect};
use windows::core::HRESULT;

use super::read::read;
use super::screen::Screen;
use super::writer::close;
use crate::record::video::convert::Converter;
use crate::record::video::muxer::Sink;
use crate::record::video::recorder::{Plan, Recorder};
use crate::record::video::writer::{Format, Mp4Writer};
use crate::record::video::{Kept, Outcome, Settings};

pub(super) fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

pub(crate) fn settings(folder: &Path, limits: Limits) -> Settings {
    Settings {
        folder: folder.to_owned(),
        name: "Recording test.mp4".into(),
        frame_rate: 30,
        // odd on purpose: 320 x 192 is recorded
        region: Rect {
            origin: Point { x: 7, y: 5 },
            width: 321,
            height: 193,
        },
        cursor: false,
        clicks: false,
        sound: false,
        limits,
    }
}

pub(crate) fn plan() -> Plan {
    Plan {
        region_origin: Point { x: 7, y: 5 },
        origin: Point { x: 7, y: 5 },
        frame: (400, 240),
    }
}

pub(super) fn real(path: &Path, format: &Format) -> windows::core::Result<(Box<dyn Sink>, bool)> {
    // the software encoder, so that every PC measures the same
    let writer = Mp4Writer::open(path, format, false)?;
    Ok((Box::new(writer), false))
}

pub(super) fn start(
    settings: Settings,
    screen: Screen,
    sink: impl FnOnce(&Path, &Format) -> windows::core::Result<(Box<dyn Sink>, bool)> + Send + 'static,
) -> (Recorder, Receiver<Outcome>) {
    let (ended, outcome) = mpsc::channel();
    let recorder = Recorder::launch(
        settings,
        plan(),
        move |sizes| {
            let input = crate::record::video::convert::Input::Bgra8;
            Ok((screen, Converter::software(input, sizes)?, false))
        },
        sink,
        Box::new(move |result| ended.send(result).unwrap()),
    )
    .unwrap();
    (recorder, outcome)
}

pub(super) fn saved(outcome: &Outcome) -> &Path {
    match &outcome.kept {
        Kept::Saved { path, bytes } => {
            assert!(*bytes > 0);
            path
        }
        other => panic!("not saved: {other:?}, {:?}", outcome.reason),
    }
}

#[test]
fn a_recording_keeps_still_time_and_drops_paused_time() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("Recording test.mp4"), b"taken").unwrap();
    // busy for 400 ms, then still
    let screen = Screen::new((400, 240), ms(400));
    let (recorder, outcome) = start(settings(folder.path(), Limits::default()), screen, real);
    let controller = recorder.controller();
    thread::sleep(ms(1300));
    controller.pause();
    thread::sleep(ms(200));
    let held = controller.status();
    thread::sleep(ms(500));
    assert!(held.paused);
    assert_eq!(controller.status().elapsed, held.elapsed);
    controller.resume();
    thread::sleep(ms(400));
    let elapsed = controller.status().elapsed;
    assert!(recorder.finish(StopReason::User, ms(5000)));
    let outcome = outcome.recv_timeout(ms(100)).unwrap();
    assert_eq!(outcome.reason, StopReason::User);
    let path = saved(&outcome);
    assert_eq!(path.file_name().unwrap(), "Recording test (2).mp4");
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);

    let video = read(path);
    assert_eq!(video.size, (320, 192));
    // 1.3 s + 0.4 s without the 0.7 s pause
    assert!(
        video.end >= ms(1600) && video.end <= ms(2400),
        "{:?}",
        video.end
    );
    assert!(
        video.end.abs_diff(elapsed) <= ms(150),
        "{:?} {elapsed:?} {:?} {:?}",
        video.end,
        outcome.duration,
        video.times
    );
    assert!(
        video.end.abs_diff(outcome.duration) <= ms(5),
        "{:?} {:?} {:?}",
        video.end,
        outcome.duration,
        video.times
    );
    // at most 30 a second while busy, at least one each half second while still
    let busy = video.times.iter().filter(|&&t| t < ms(400)).count();
    assert!((6..=14).contains(&busy), "{busy}");
    let longest = video.times.windows(2).map(|w| w[1] - w[0]).max().unwrap();
    assert!(longest <= ms(600), "{longest:?}");
    close(video.pixel(video.at(ms(50)), 100, 100), yuv(255, 0, 0), 4);
    close(video.pixel(video.at(ms(1500)), 100, 100), yuv(0, 0, 255), 4);
    // the mark at the region's corner: the crop starts there
    close(video.pixel(video.at(ms(1500)), 4, 4), yuv(255, 255, 255), 4);
}

#[test]
fn a_changed_monitor_and_a_time_limit_end_and_keep_the_file() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let mut screen = Screen::new((400, 240), ms(100));
    screen.resized = Some(ms(300));
    let (recorder, outcome) = start(settings(folder.path(), Limits::default()), screen, real);
    let result = outcome.recv_timeout(ms(5000)).unwrap();
    assert_eq!(result.reason, StopReason::DisplayChanged);
    assert!(read(saved(&result)).end >= ms(250));
    drop(recorder);

    let limits = Limits {
        duration: Some(ms(100)),
        bytes: None,
    };
    let (recorder, outcome) = start(
        settings(folder.path(), limits),
        Screen::new((400, 240), ms(100)),
        real,
    );
    let result = outcome.recv_timeout(ms(5000)).unwrap();
    assert_eq!(result.reason, StopReason::TimeLimit);
    saved(&result);
    drop(recorder);
}

#[test]
fn discard_and_a_start_that_fails_leave_no_file() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let screen = Screen::new((400, 240), ms(100));
    let (recorder, outcome) = start(settings(folder.path(), Limits::default()), screen, real);
    recorder.controller().stop(StopReason::Discard);
    let result = outcome.recv_timeout(ms(5000)).unwrap();
    assert_eq!(
        (result.reason, result.kept),
        (StopReason::Discard, Kept::Nothing)
    );
    drop(recorder);

    let failed = Recorder::launch(
        settings(folder.path(), Limits::default()),
        plan(),
        |_| Err::<(Screen, Converter, bool), _>(crate::grab::GrabError::Unsupported),
        real,
        Box::new(|_| panic!("nobody to tell")),
    );
    assert!(failed.is_err());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

/// Writes boxes as a fragmented file has them and fails like a full disk.
pub(super) struct FillsUp {
    pub(super) file: File,
    pub(super) left: u32,
}

pub(super) fn boxed(name: &[u8; 4]) -> Vec<u8> {
    let mut data = 16u32.to_be_bytes().to_vec();
    data.extend(name);
    data.extend([0; 8]);
    data
}

impl Sink for FillsUp {
    fn picture(
        &mut self,
        _: &[u8],
        _: Duration,
        _: Duration,
        _: bool,
    ) -> windows::core::Result<()> {
        self.file.write_all(&boxed(b"moof")).unwrap();
        if self.left == 0 {
            return Err(HRESULT(0x8007_0070_u32 as i32).into());
        }
        self.left -= 1;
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
        Err(HRESULT(0x8007_0070_u32 as i32).into())
    }
}

#[test]
fn a_full_disk_ends_the_recording_and_keeps_the_complete_part() {
    let _limit = super::time_limit(40);
    for (left, kept_bytes) in [(3, Some(16 + 3 * 32)), (0, None)] {
        let folder = tempfile::tempdir().unwrap();
        let screen = Screen::new((400, 240), ms(2000));
        let (recorder, outcome) = start(
            settings(folder.path(), Limits::default()),
            screen,
            move |path, _| {
                let mut file = File::create_new(path).unwrap();
                file.write_all(&boxed(b"moov")).unwrap();
                Ok((Box::new(FillsUp { file, left }) as Box<dyn Sink>, false))
            },
        );
        let result = outcome.recv_timeout(ms(5000)).unwrap();
        assert_eq!(result.reason, StopReason::DiskFull);
        match kept_bytes {
            Some(wanted) => {
                assert!(matches!(result.kept, Kept::Saved { bytes, .. } if bytes == wanted))
            }
            None => {
                assert_eq!(result.kept, Kept::Nothing);
                assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
            }
        }
        drop(recorder);
    }
}
