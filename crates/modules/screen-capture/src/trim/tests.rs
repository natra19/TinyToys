use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tt_win::record::read::{Info, Picture, ReadError, Trimmed};

use super::model::{Cut, Grab, clock};
use super::player::{Open, Reel, THUMBS, shrink};
use super::saver::{Cutter, Job};
use super::trimmer::{Ended, Phase, TrimCommand, TrimMessage, TrimNext, Trimmer};

const FRAME: Duration = Duration::from_millis(20);

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

/// Two seconds of 20 ms frames with a key frame every half second.
fn info() -> Info {
    Info {
        width: 64,
        height: 36,
        duration: ms(2000),
        key_frames: [0, 500, 1000, 1500].map(ms).to_vec(),
        frames: 100,
        sound: false,
        bytes: 1,
    }
}

fn picture(time: Duration) -> Picture {
    Picture {
        time,
        width: 4,
        height: 2,
        rgba: vec![128; 32],
    }
}

/// How often the fake decoded.
#[derive(Clone, Default)]
struct Decoded(Arc<AtomicUsize>);

struct Film {
    shown: u64,
    decoded: Decoded,
}

impl Film {
    fn show(&mut self, frame: u64) -> Picture {
        self.shown = frame;
        self.decoded.0.fetch_add(1, SeqCst);
        picture(FRAME * frame as u32)
    }
}

impl Reel for Film {
    fn info(&self) -> Info {
        info()
    }

    fn at(&mut self, at: Duration, _: &AtomicBool) -> Result<Picture, ReadError> {
        let frame = (at.as_millis() / FRAME.as_millis()).min(99) as u64;
        Ok(self.show(frame))
    }

    fn next(&mut self, _: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Ok((self.shown < 99).then(|| self.show(self.shown + 1)))
    }

    fn previous(&mut self, _: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Ok((self.shown > 0).then(|| self.show(self.shown - 1)))
    }
}

/// Fails once when told to, else waits while held.
#[derive(Default)]
struct Scissors {
    error: Mutex<Option<ReadError>>,
    hold: AtomicBool,
    jobs: Mutex<Vec<Job>>,
    cancelled: AtomicBool,
    /// Past the point where cancelling works: the file is made all the same.
    stubborn: AtomicBool,
}

impl Cutter for Scissors {
    fn cut(
        &self,
        job: &Job,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(f32),
    ) -> Result<Trimmed, ReadError> {
        self.jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(job.clone());
        progress(0.4);
        let until = Instant::now() + Duration::from_secs(10);
        while self.hold.load(SeqCst) {
            assert!(Instant::now() < until, "never released");
            if cancel.load(SeqCst) && !self.stubborn.load(SeqCst) {
                self.cancelled.store(true, SeqCst);
                return Err(ReadError::Cancelled);
            }
            std::thread::sleep(ms(2));
        }
        if let Some(error) = self
            .error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            return Err(error);
        }
        Ok(Trimmed {
            path: PathBuf::from("a (trimmed).mp4"),
            start: job.start,
            end: job.end,
            bytes: 10,
            tracks_left_out: false,
        })
    }
}

struct Rig {
    trimmer: Trimmer,
    inbox: Receiver<TrimMessage>,
    scissors: Arc<Scissors>,
    decoded: Decoded,
}

impl Rig {
    fn with(open: Open, decoded: Decoded) -> Self {
        let (send, inbox) = mpsc::channel();
        let send = Mutex::new(send);
        let scissors = Arc::<Scissors>::default();
        let trimmer = Trimmer::new(
            PathBuf::from("a.mp4"),
            open,
            scissors.clone(),
            Arc::new(move |message| {
                // the test is over when nobody listens
                let _ = send
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .send(message);
            }),
        );
        Self {
            trimmer,
            inbox,
            scissors,
            decoded,
        }
    }

    /// Open, with its thumbnails made.
    fn open() -> Self {
        let decoded = Decoded::default();
        let film = Film {
            shown: 0,
            decoded: decoded.clone(),
        };
        let mut rig = Self::with(Box::new(move |_| Ok(Box::new(film))), decoded);
        rig.until(|t| (0..THUMBS).all(|i| t.thumb(i).is_some()));
        assert_eq!(rig.trimmer.phase(), Phase::Ready);
        rig
    }

    #[track_caller]
    fn until(&mut self, done: impl Fn(&Trimmer) -> bool) -> TrimNext {
        while !done(&self.trimmer) {
            let message = self
                .inbox
                .recv_timeout(Duration::from_secs(10))
                .expect("a message");
            match self.trimmer.handle(message) {
                TrimNext::Stay => {}
                next => return next,
            }
        }
        TrimNext::Stay
    }

    fn command(&mut self, command: TrimCommand) -> TrimNext {
        self.trimmer.command(command)
    }

    fn cut(&self) -> &Cut {
        self.trimmer.cut().expect("open")
    }

    #[track_caller]
    fn until_picture(&mut self, at: Duration) {
        self.until(|t| t.picture().is_some_and(|p| p.time == at));
    }
}

#[test]
fn the_start_moves_to_a_key_frame_and_the_end_is_kept_to_the_frame() {
    let mut cut = Cut::new(&info());
    cut.set_start(ms(930));
    assert_eq!(cut.start, ms(500));
    cut.set_end(ms(1234));
    assert_eq!(cut.end, ms(1234));
    cut.set_start(ms(1900));
    assert_eq!(cut.start, ms(1000), "stays before the end");
    cut.set_end(Duration::ZERO);
    assert_eq!(cut.end, ms(1020), "at least one frame");
    assert_eq!(cut.snap_note(), "Cuts snap to key frames, up to 1 s apart.");
}

#[test]
fn a_press_takes_the_nearer_grip_else_the_position() {
    let cut = Cut::new(&info());
    assert_eq!(cut.grab(3.0, 400.0), Grab::Start);
    assert_eq!(cut.grab(395.0, 400.0), Grab::End);
    assert_eq!(cut.grab(200.0, 400.0), Grab::Position);
    assert_eq!(cut.time_at(100.0, 400.0), ms(500));
    assert_eq!(clock(ms(12_449)), "0:12.4");
}

#[test]
fn a_video_with_one_key_frame_says_so() {
    let mut one = info();
    one.key_frames = vec![Duration::ZERO];
    assert_eq!(
        Cut::new(&one).snap_note(),
        "This video can only be cut at its start."
    );
}

#[test]
fn dragging_the_grips_snaps_and_shows_the_real_start() {
    let mut rig = Rig::open();
    rig.command(TrimCommand::Press(0.0, 200.0));
    rig.command(TrimCommand::Drag(93.0, 200.0));
    rig.command(TrimCommand::Release);
    assert_eq!(rig.cut().start, ms(500));
    assert_eq!(rig.trimmer.face().range, "Start 0:00.5 \u{b7} End 0:02.0");
    rig.until_picture(ms(500));
    rig.command(TrimCommand::Press(200.0, 200.0));
    rig.command(TrimCommand::Drag(150.0, 200.0));
    assert_eq!(rig.cut().end, ms(1500));
    rig.until_picture(ms(1480));
}

#[test]
fn many_drags_decode_only_a_few_pictures_and_idling_decodes_none() {
    let mut rig = Rig::open();
    let before = rig.decoded.0.load(SeqCst);
    rig.command(TrimCommand::Press(100.0, 200.0));
    for x in 0..=2000 {
        rig.command(TrimCommand::Drag(20.0 + x as f32 / 20.0, 200.0));
    }
    rig.until_picture(ms(1200));
    let after = rig.decoded.0.load(SeqCst);
    assert!(after - before < 2000, "{} decodes", after - before);
    std::thread::sleep(ms(100));
    assert_eq!(rig.decoded.0.load(SeqCst), after);
}

#[test]
fn arrows_step_one_frame_and_i_and_o_mark_there() {
    let mut rig = Rig::open();
    rig.command(TrimCommand::Press(130.0, 200.0));
    rig.command(TrimCommand::Release);
    rig.until_picture(ms(1300));
    rig.command(TrimCommand::Step(1));
    rig.until_picture(ms(1320));
    assert_eq!(rig.cut().at, ms(1320));
    rig.command(TrimCommand::MarkEnd);
    assert_eq!(rig.cut().end, ms(1340));
    rig.command(TrimCommand::Step(-1));
    rig.until_picture(ms(1300));
    rig.command(TrimCommand::MarkStart);
    assert_eq!(rig.cut().start, ms(1000));
}

#[test]
fn playing_stops_at_the_end_grip_and_takes_its_time() {
    let mut rig = Rig::open();
    rig.command(TrimCommand::Press(200.0, 200.0));
    rig.command(TrimCommand::Drag(30.0, 200.0));
    rig.command(TrimCommand::Release);
    assert_eq!(rig.cut().end, ms(300));
    let started = Instant::now();
    rig.command(TrimCommand::PlayPause);
    assert_eq!(rig.trimmer.phase(), Phase::Playing);
    rig.until(|t| t.phase() == Phase::Ready);
    assert!(started.elapsed() >= ms(280), "{:?}", started.elapsed());
    let last = rig.trimmer.picture().expect("a picture").time;
    assert_eq!(last, ms(280));
}

#[test]
fn a_copy_of_the_kept_part_is_made_and_the_window_is_done() {
    let mut rig = Rig::open();
    rig.command(TrimCommand::Press(0.0, 200.0));
    rig.command(TrimCommand::Drag(60.0, 200.0));
    rig.command(TrimCommand::Save);
    assert_eq!(rig.trimmer.phase(), Phase::Saving);
    let TrimNext::Done(trimmed) = rig.until(|_| false) else {
        panic!("not done");
    };
    assert_eq!((trimmed.start, trimmed.end), (ms(500), ms(2000)));
    let jobs = rig.scissors.jobs.lock().expect("free").clone();
    let (folder, name) = jobs[0].target().expect("a name");
    assert_eq!(
        (folder, name.as_str()),
        (std::path::Path::new(""), "a (trimmed).mp4")
    );
}

#[test]
fn a_save_that_fails_says_why_and_can_be_tried_again() {
    let mut rig = Rig::open();
    *rig.scissors.error.lock().expect("free") = Some(ReadError::DiskFull);
    rig.command(TrimCommand::Save);
    rig.until(|t| !t.is_saving());
    assert_eq!(rig.trimmer.phase(), Phase::Ready);
    assert_eq!(rig.trimmer.face().error, "Not saved: the disk is full.");
    rig.command(TrimCommand::Save);
    assert_eq!(rig.trimmer.face().error, "");
}

#[test]
fn closing_during_a_save_asks_and_cancel_does_not() {
    let mut rig = Rig::open();
    rig.scissors.hold.store(true, SeqCst);
    rig.command(TrimCommand::Save);
    rig.command(TrimCommand::Close);
    assert_eq!(rig.trimmer.phase(), Phase::Asking);
    rig.command(TrimCommand::Escape);
    assert_eq!(rig.trimmer.phase(), Phase::Saving);
    rig.command(TrimCommand::CancelSave);
    assert_eq!(rig.trimmer.phase(), Phase::Ready);
    rig.command(TrimCommand::Save);
    rig.command(TrimCommand::Close);
    assert!(matches!(
        rig.command(TrimCommand::StopAndClose),
        TrimNext::Close
    ));
    let until = Instant::now() + Duration::from_secs(10);
    while !rig.scissors.cancelled.load(SeqCst) {
        assert!(Instant::now() < until, "not cancelled");
        std::thread::sleep(ms(2));
    }
}

#[test]
fn a_file_that_is_gone_is_said_and_only_closes() {
    let open: Open = Box::new(|_| {
        Err(ReadError::Io(std::io::Error::from(
            std::io::ErrorKind::NotFound,
        )))
    });
    let mut rig = Rig::with(open, Decoded::default());
    rig.until(|t| t.phase() == Phase::Broken);
    assert_eq!(rig.trimmer.face().error, "The file was moved or deleted.");
    rig.command(TrimCommand::Save);
    assert!(rig.scissors.jobs.lock().expect("free").is_empty());
    assert!(matches!(rig.command(TrimCommand::Escape), TrimNext::Close));
}

#[test]
fn thumbnails_are_smaller_averages() {
    let big = Picture {
        time: Duration::ZERO,
        width: 4,
        height: 4,
        rgba: [[0_u8; 4], [100; 4]].concat().repeat(8),
    };
    let small = shrink(&big, 2);
    assert_eq!((small.width, small.height), (2, 2));
    assert!(small.rgba.iter().all(|value| *value == 50));
}

/// A picture every half second, as a still screen gives, at an average of 20 ms.
struct Still {
    at: u64,
}

impl Reel for Still {
    fn info(&self) -> Info {
        info()
    }

    fn at(&mut self, at: Duration, _: &AtomicBool) -> Result<Picture, ReadError> {
        self.at = (at.as_millis() as u64 / 500).min(3);
        Ok(picture(ms(self.at * 500)))
    }

    fn next(&mut self, _: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Ok((self.at < 3).then(|| {
            self.at += 1;
            picture(ms(self.at * 500))
        }))
    }

    fn previous(&mut self, _: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        Ok(None)
    }
}

#[test]
fn play_after_the_end_starts_again_at_the_start_grip() {
    let open: Open = Box::new(|_| Ok(Box::new(Still { at: 0 })));
    let mut rig = Rig::with(open, Decoded::default());
    rig.until(|t| t.phase() == Phase::Ready);
    rig.command(TrimCommand::Press(150.0, 200.0));
    rig.command(TrimCommand::Release);
    rig.command(TrimCommand::PlayPause);
    rig.until(|t| t.phase() == Phase::Ready);
    assert_eq!(rig.cut().at, ms(2000));
    rig.command(TrimCommand::PlayPause);
    assert_eq!(rig.cut().at, Duration::ZERO);
}

#[test]
fn marking_the_end_while_playing_stops_there() {
    let mut rig = Rig::open();
    rig.command(TrimCommand::PlayPause);
    rig.until(|t| t.picture().is_some_and(|p| p.time >= ms(100)));
    rig.command(TrimCommand::MarkEnd);
    assert_eq!(rig.trimmer.phase(), Phase::Ready);
    assert!(rig.cut().end < ms(2000));
    rig.command(TrimCommand::PlayPause);
    assert_eq!(rig.cut().at, Duration::ZERO, "at the end grip");
}

/// A save that cannot be stopped any more, held until it is released.
fn saving() -> Rig {
    let mut rig = Rig::open();
    rig.scissors.hold.store(true, SeqCst);
    rig.scissors.stubborn.store(true, SeqCst);
    rig.command(TrimCommand::Save);
    rig
}

#[test]
fn a_copy_finished_after_cancel_is_told() {
    let mut rig = saving();
    rig.command(TrimCommand::CancelSave);
    assert!(rig.trimmer.is_pending() && !rig.trimmer.is_saving());
    rig.scissors.hold.store(false, SeqCst);
    assert!(matches!(rig.until(|_| false), TrimNext::Late(_)));
    assert!(!rig.trimmer.is_pending());
}

#[test]
fn closing_never_waits_and_a_late_copy_is_still_told() {
    let mut rig = saving();
    rig.command(TrimCommand::Close);
    let started = Instant::now();
    assert!(matches!(
        rig.command(TrimCommand::StopAndClose),
        TrimNext::Close
    ));
    rig.trimmer.retire();
    assert!(started.elapsed() < ms(500));
    assert!(rig.trimmer.is_pending());
    rig.scissors.hold.store(false, SeqCst);
    assert!(matches!(rig.until(|_| false), TrimNext::Late(_)));
}

#[test]
fn quitting_waits_a_bounded_time_and_says_what_is_there() {
    let soon = || Instant::now() + ms(50);
    let mut rig = saving();
    assert_eq!(
        rig.trimmer.end(soon()),
        Ended {
            unfinished: true,
            ..Ended::default()
        }
    );
    rig.scissors.hold.store(false, SeqCst);

    let mut rig = saving();
    rig.scissors.hold.store(false, SeqCst);
    let ended = rig.trimmer.end(Instant::now() + ms(5000));
    assert!(ended.saved && !ended.lost);

    let mut rig = Rig::open();
    rig.scissors.hold.store(true, SeqCst);
    rig.command(TrimCommand::Save);
    let ended = rig.trimmer.end(Instant::now() + ms(5000));
    assert!(ended.lost && !ended.saved);

    // the user stopped it: nothing is lost
    rig.command(TrimCommand::Save);
    rig.command(TrimCommand::CancelSave);
    assert_eq!(rig.trimmer.end(Instant::now() + ms(5000)), Ended::default());
}

#[test]
fn the_window_is_reminded_only_while_it_saves() {
    let mut rig = saving();
    rig.trimmer.remind();
    assert!(rig.trimmer.face().reminded);
    rig.command(TrimCommand::CancelSave);
    assert!(!rig.trimmer.face().reminded);
    rig.scissors.hold.store(false, SeqCst);
}

/// A preview with a damaged stretch in the middle.
struct Patchy(Film);

impl Reel for Patchy {
    fn info(&self) -> Info {
        info()
    }

    fn at(&mut self, at: Duration, cancel: &AtomicBool) -> Result<Picture, ReadError> {
        if (ms(900)..ms(1100)).contains(&at) {
            return Err(ReadError::Damaged);
        }
        self.0.at(at, cancel)
    }

    fn next(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        self.0.next(cancel)
    }

    fn previous(&mut self, cancel: &AtomicBool) -> Result<Option<Picture>, ReadError> {
        self.0.previous(cancel)
    }
}

#[test]
fn a_thumbnail_that_fails_leaves_a_gap_and_nothing_more() {
    let film = Film {
        shown: 0,
        decoded: Decoded::default(),
    };
    let open: Open = Box::new(move |_| Ok(Box::new(Patchy(film))));
    let mut rig = Rig::with(open, Decoded::default());
    rig.until(|t| t.thumb(THUMBS - 1).is_some());
    assert_eq!(rig.trimmer.phase(), Phase::Ready);
    assert!(rig.trimmer.thumb(5).is_none());
}

#[test]
fn the_window_is_lower_on_a_small_screen_and_the_notice_fits_what_happened() {
    let place = |height, dpi| crate::shot::Place {
        work: tt_core::capture::Rect::from_edges(0, 0, 1920, height),
        dpi,
    };
    // 1080p with a taskbar of 48 logical pixels, then 768p at 125 %
    for (work, dpi, tall) in [
        (1032, 96, 598.0),
        (1020, 120, 598.0),
        (1008, 144, 598.0),
        (996, 168, 529.0),
        (984, 192, 452.0),
        (708, 120, 526.0),
    ] {
        let height = crate::trim::height(place(work, dpi));
        assert_eq!(height, tall, "{dpi} dpi");
        assert!((height + 40.0) * dpi as f32 / 96.0 <= work as f32 || tall == 598.0);
    }
    use crate::output::trim_notice;
    use crate::record::text;
    let one = |saved, lost, unfinished| Ended {
        saved,
        lost,
        unfinished,
    };
    assert_eq!(trim_notice(&[]), None);
    assert_eq!(trim_notice(&[one(false, false, false)]), None);
    assert_eq!(
        trim_notice(&[one(true, false, false)]),
        Some(text::COPY_SAVED)
    );
    assert_eq!(
        trim_notice(&[one(true, false, false), one(false, true, false)]),
        Some(text::COPY_NOT_SAVED)
    );
    assert_eq!(
        trim_notice(&[one(false, false, true)]),
        Some(text::COPY_UNFINISHED)
    );
}
