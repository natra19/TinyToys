//! CPU use of recordings of generated frames; run by hand, a number and not a gate.

use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use tt_core::capture::record::stop::{Limits, StopReason};
use tt_core::capture::{Point, Rect};
use windows::Win32::Foundation::FILETIME;
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetProcessTimes, SetPriorityClass,
};

use super::screen::solid;
use crate::grab::GrabError;
use crate::record::video::Settings;
use crate::record::video::convert::{Converter, Input};
use crate::record::video::feed::{Feed, Shot};
use crate::record::video::mf::clock;
use crate::record::video::muxer::Sink;
use crate::record::video::recorder::{Plan, Recorder};
use crate::record::video::writer::Mp4Writer;

/// 60 new pictures a second from two that are made once: a read costs one copy, about what the
/// real screen's read costs the CPU, and making the pictures costs nothing.
struct Ready {
    size: (u32, u32),
    frames: [Arc<Vec<u8>>; 2],
    count: u64,
    sent: Duration,
}

impl Ready {
    fn new(size: (u32, u32)) -> Self {
        let frames = [[0, 0, 255], [255, 0, 0]].map(|colour| Arc::new(solid(size, colour)));
        Self {
            size,
            frames,
            count: 0,
            sent: Duration::ZERO,
        }
    }
}

struct Taken {
    time: Duration,
    size: (u32, u32),
    frame: Arc<Vec<u8>>,
}

impl Shot for Taken {
    fn time(&self) -> Duration {
        self.time
    }

    fn size(&self) -> (u32, u32) {
        self.size
    }

    fn read(&self, _: Rect) -> Result<Vec<u8>, GrabError> {
        Ok(Vec::clone(&self.frame))
    }
}

impl Feed for Ready {
    type Shot = Taken;

    fn next(&mut self, timeout: Duration) -> Result<Option<Taken>, GrabError> {
        const REFRESH: Duration = Duration::from_millis(16);
        thread::sleep(timeout.min(REFRESH));
        let now = clock();
        if now - self.sent < REFRESH {
            return Ok(None);
        }
        self.sent = now;
        self.count += 1;
        Ok(Some(Taken {
            time: now,
            size: self.size,
            // changes 4 times a second
            frame: Arc::clone(&self.frames[(self.count / 16 % 2) as usize]),
        }))
    }
}

fn cpu_time() -> Duration {
    let mut times = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut times;
    // SAFETY: the pseudo handle of this process and valid out pointers.
    unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) }.unwrap();
    let ticks = |t: &FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(&times[2]) + ticks(&times[3])) * 100)
}

fn measure(size: (u32, u32), hardware: bool) {
    let folder = tempfile::tempdir().unwrap();
    let settings = Settings {
        folder: folder.path().to_owned(),
        name: "m.mp4".into(),
        frame_rate: 30,
        region: Rect {
            origin: Point::default(),
            width: size.0,
            height: size.1,
        },
        cursor: false,
        clicks: false,
        sound: false,
        limits: Limits::default(),
    };
    let plan = Plan {
        region_origin: Point::default(),
        origin: Point::default(),
        frame: size,
    };
    let screen = Ready::new(size);
    let (ended, outcome) = mpsc::channel();
    let recorder = Recorder::launch(
        settings,
        plan,
        move |sizes| Ok((screen, Converter::new(Input::Bgra8, sizes)?, false)),
        move |path, format| {
            let writer = if hardware {
                Mp4Writer::create(path, format)?
            } else {
                Mp4Writer::open(path, format, false)?
            };
            let hardware = writer.hardware();
            Ok((Box::new(writer) as Box<dyn Sink>, hardware))
        },
        Box::new(move |result| ended.send(result).unwrap()),
    )
    .unwrap();
    let (cpu, wall) = (cpu_time(), Instant::now());
    thread::sleep(Duration::from_secs(6));
    let (cpu, wall) = (cpu_time() - cpu, wall.elapsed());
    let status = recorder.controller().status();
    assert!(recorder.finish(StopReason::User, Duration::from_secs(10)));
    let result = outcome.recv_timeout(Duration::from_secs(5)).unwrap();
    let frames = match &result.kept {
        crate::record::video::Kept::Saved { path, .. } => super::read::read(path).times.len(),
        other => panic!("{other:?}"),
    };
    let cores = thread::available_parallelism().map_or(1, usize::from);
    println!(
        "{} x {}, hardware encoder {}, {frames} frames in {:.1} s, dropped {}, CPU {:.0} % of one core \
         ({:.1} % of {cores} threads)",
        size.0,
        size.1,
        status.hardware,
        result.duration.as_secs_f64(),
        result.dropped,
        cpu.as_secs_f64() / wall.as_secs_f64() * 100.0,
        cpu.as_secs_f64() / wall.as_secs_f64() * 100.0 / cores as f64,
    );
}

#[test]
#[ignore = "a measurement: run alone, in release, with --ignored --nocapture"]
fn cpu_use_of_a_recording() {
    let _limit = super::time_limit(120);
    // SAFETY: the pseudo handle of this process.
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) }.unwrap();
    for size in [(1920, 1080), (3840, 2160)] {
        for hardware in [true, false] {
            measure(size, hardware);
        }
    }
}
