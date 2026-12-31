//! A running recording: the handle, and what its two threads share.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use tt_core::capture::Point;
use tt_core::capture::record::plan::{Sizes, bit_rate, frame_rate, sizes};
use tt_core::capture::record::queue::Item;
use tt_core::capture::record::stop::{StopReason, can_start};
use tt_core::capture::record::timeline::Timeline;

use super::convert::{Converter, Input, Render};
use super::feed::Feed;
use super::muxer::Sink;
use super::writer::{Format, Mp4Writer};
use super::{Outcome, RecordError, SOUND_CHANNELS, SOUND_RATE, Settings, available, clock, output};
use crate::grab::{self, FrameSource, GrabError, PixelFormat, Source};

mod capture;
mod gif;
mod plan;
mod shared;
mod write;

pub use gif::GifOutcome;
pub(crate) use plan::Plan;
use plan::monitor_of;
use shared::watch;
pub(crate) use shared::{STALL, Shared, Sound, lock};

/// Longest the end of a recording is waited for when the handle is dropped.
const FINISH: Duration = Duration::from_secs(10);
/// How long a thread that is done with its work is given to end before it is left behind.
const JOIN: Duration = Duration::from_millis(500);
/// What the handle asks of the capture thread. The timeline is already changed.
pub(crate) enum Command {
    /// The pause begins at this media time.
    Pause(Duration),
    Resume,
    /// A mouse button press, on the virtual desktop.
    Click(Point, Duration),
    Stop(StopReason),
}

/// What a recording shows while it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Without the pauses.
    pub elapsed: Duration,
    pub paused: bool,
    pub dropped: u64,
    pub hardware: bool,
    /// The file is taking long to be written; the outcome comes when it is done.
    pub saving_slowly: bool,
}

/// Stops, pauses and watches a recording; cheap to copy to another thread.
#[derive(Clone)]
pub struct Controller {
    commands: Sender<Command>,
    shared: Arc<Shared>,
}

impl Controller {
    pub fn pause(&self) {
        // Changed here, so that pictures and sound see it at once. The lock is held while
        // sending: pause and resume arrive in the order they happened.
        let mut line = lock(&self.shared.timeline);
        if let Some(line) = line.as_mut()
            && !line.is_paused()
        {
            let now = clock();
            line.pause(now);
            let _ = self.commands.send(Command::Pause(line.elapsed(now)));
        }
    }

    pub fn resume(&self) {
        let mut line = lock(&self.shared.timeline);
        if let Some(line) = line.as_mut()
            && line.is_paused()
        {
            line.resume(clock());
            let _ = self.commands.send(Command::Resume);
        }
    }

    pub fn click(&self, at: Point) {
        let _ = self.commands.send(Command::Click(at, clock()));
    }

    /// Ends the recording; the outcome goes to the `on_end` of [`Recorder::start`].
    /// `Discard` keeps nothing.
    pub fn stop(&self, reason: StopReason) {
        if reason == StopReason::Discard {
            // Holds even when the recording is already ending for another reason.
            self.shared.discard.store(true, SeqCst);
        }
        // The thread is gone when it already ended on its own.
        let _ = self.commands.send(Command::Stop(reason));
    }

    pub fn status(&self) -> Status {
        let saving_slowly = self.shared.writer_stalled();
        let line = lock(&self.shared.timeline);
        Status {
            saving_slowly,
            elapsed: line.as_ref().map_or(Duration::ZERO, |l| l.elapsed(clock())),
            paused: line.as_ref().is_some_and(Timeline::is_paused),
            dropped: self.shared.dropped.load(SeqCst),
            hardware: self.shared.hardware.load(SeqCst),
        }
    }

    #[cfg(test)]
    pub(crate) fn poison_timeline(&self) {
        let shared = Arc::clone(&self.shared);
        let panicked = thread::spawn(move || {
            let _held = lock(&shared.timeline);
            panic!("poisoned on purpose");
        });
        assert!(panicked.join().is_err());
    }
}

/// Where the sound thread hands its blocks in.
#[derive(Clone)]
pub struct SoundInput(Arc<Shared>);

impl SoundInput {
    /// `samples` are 48 kHz interleaved stereo, the first captured at `at` on [`super::clock`].
    /// What was captured before the video began, in a pause or after the end is left out.
    /// The track is not filled: the caller delivers a continuous stream.
    pub fn push(&self, at: Duration, samples: &[i16]) {
        let channels = SOUND_CHANNELS as usize;
        let clip = lock(&self.0.timeline)
            .as_ref()
            .and_then(|line| line.clip(at, samples.len() / channels, SOUND_RATE));
        if let Some((skip, take, time)) = clip {
            let samples = samples[skip * channels..(skip + take) * channels].to_vec();
            self.0.push(Item::Sound(Sound { samples, time }));
        }
    }
}

/// A recording from start to finish. Dropping it ends it and waits for the file.
pub struct Recorder {
    controller: Controller,
    finished: Receiver<()>,
    threads: Vec<JoinHandle<()>>,
    /// The monitor was HDR but only 8-bit frames could be had: colours may look washed out.
    washed_out: bool,
    part: PathBuf,
    frame_rate: u32,
}

impl Recorder {
    /// Returns once the first picture is on its way. `on_end` is called once, on the writer
    /// thread, however the recording ends; it must not drop or finish the recorder, which
    /// waits for that thread.
    pub fn start(
        settings: Settings,
        on_end: impl FnOnce(Outcome) + Send + 'static,
    ) -> Result<Self, RecordError> {
        if !available() {
            return Err(RecordError::NoMediaFoundation);
        }
        let monitor = monitor_of(&settings)?;
        let plan = Plan::new(&settings, monitor);
        let source = Source::Monitor(settings.region.origin);
        let cursor = settings.cursor;
        // HDR frames when the monitor is HDR and they can be had.
        let hdr = grab::monitor_colour(settings.region.origin)
            .ok()
            .filter(|colour| colour.hdr);
        let open = move |sizes: Sizes| {
            let mut washed_out = false;
            if let Some(colour) = hdr {
                let input = Input::Float16 {
                    sdr_white: colour.sdr_white,
                };
                let float = Converter::new(input, sizes).and_then(|converter| {
                    let feed = FrameSource::start(source, PixelFormat::Float16, cursor)?;
                    Ok((feed, converter))
                });
                match float {
                    Ok((feed, converter)) => return Ok((feed, converter, false)),
                    Err(_) => washed_out = true,
                }
            }
            let converter = Converter::new(Input::Bgra8, sizes)?;
            let feed = FrameSource::start(source, PixelFormat::Bgra8, cursor)?;
            Ok((feed, converter, washed_out))
        };
        let sink = |path: &std::path::Path, format: &Format| {
            let writer = Mp4Writer::create(path, format)?;
            let hardware = writer.hardware();
            Ok((Box::new(writer) as Box<dyn Sink>, hardware))
        };
        Self::launch(settings, plan, open, sink, Box::new(on_end))
    }

    /// The same with the pictures and the file given from outside.
    pub(crate) fn launch<F: Feed + 'static, R: Render + 'static>(
        settings: Settings,
        plan: Plan,
        open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError> + Send + 'static,
        sink: impl FnOnce(&std::path::Path, &Format) -> windows::core::Result<(Box<dyn Sink>, bool)>
        + Send
        + 'static,
        on_end: Box<dyn FnOnce(Outcome) + Send>,
    ) -> Result<Self, RecordError> {
        let sink = |path: &Path, format: &Format, _: (u32, u32)| sink(path, format);
        Self::run(settings, None, plan, open, sink, on_end)
    }

    /// As [`Self::launch`], but what is written to `raw` is not a video to publish: it stays
    /// there as `Kept::Part`. The sink also gets the size of the pictures `open` gives.
    fn launch_raw<F: Feed + 'static, R: Render + 'static>(
        settings: Settings,
        raw: PathBuf,
        plan: Plan,
        open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError> + Send + 'static,
        sink: impl FnOnce(&Path, &Format, (u32, u32)) -> windows::core::Result<(Box<dyn Sink>, bool)>
        + Send
        + 'static,
        on_end: Box<dyn FnOnce(Outcome) + Send>,
    ) -> Result<Self, RecordError> {
        Self::run(settings, Some(raw), plan, open, sink, on_end)
    }

    fn run<F: Feed + 'static, R: Render + 'static>(
        mut settings: Settings,
        raw: Option<PathBuf>,
        plan: Plan,
        open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError> + Send + 'static,
        sink: impl FnOnce(&Path, &Format, (u32, u32)) -> windows::core::Result<(Box<dyn Sink>, bool)>
        + Send
        + 'static,
        on_end: Box<dyn FnOnce(Outcome) + Send>,
    ) -> Result<Self, RecordError> {
        let sizes =
            sizes(settings.region.width, settings.region.height).ok_or(RecordError::TooSmall)?;
        let is_raw = raw.is_some();
        let part = match raw {
            Some(raw) => raw,
            None => output::part_path(&settings.folder, &settings.name)?,
        };
        let free = output::least_free(&part, &settings.folder, output::free_space);
        if !free.is_none_or(can_start) {
            return Err(RecordError::NotEnoughSpace);
        }
        // No H.264 level takes the largest pictures at 60.
        settings.frame_rate = frame_rate(sizes.video, settings.frame_rate);
        let format = Format {
            width: sizes.video.0,
            height: sizes.video.1,
            frame_rate: settings.frame_rate,
            bit_rate: bit_rate(sizes.video, settings.frame_rate),
            sound: settings.sound,
        };
        let shared = Arc::new(Shared::default());
        let (commands, received) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let controller = Controller { commands, shared };
        let mut this = Self {
            controller: controller.clone(),
            finished,
            threads: Vec::new(),
            washed_out: false,
            part: part.clone(),
            frame_rate: settings.frame_rate,
        };
        let (written, writing) = mpsc::channel();
        let watched = Arc::clone(&controller.shared);
        let job = write::Job {
            part,
            settings: settings.clone(),
            format,
            controller: controller.clone(),
            done: written,
            raw: is_raw,
        };
        let crop = sizes.crop;
        let sink = move |path: &Path, format: &Format| sink(path, format, crop);
        let (thread, ready) = write::spawn(job, sink, on_end)?;
        this.threads.push(thread);
        let watcher = thread::Builder::new()
            .name("tt-record-watch".into())
            .spawn(move || {
                watch(&watched, &writing);
                drop(done);
            })
            // The writer would wait for a capture that never comes.
            .inspect_err(|_| controller.shared.abandon())?;
        this.threads.push(watcher);
        // On an error from here on, dropping `this` ends and joins what was started.
        match ready.recv_timeout(STALL) {
            Ok(opened) => opened?,
            Err(_) => {
                // The writer is stuck or slow: it removes its file when it comes back.
                controller.shared.abandon();
                this.threads.clear();
                return Err(RecordError::Thread);
            }
        }
        let job = capture::Job {
            plan,
            sizes,
            frame_rate: settings.frame_rate,
            clicks: settings.clicks.then(|| controller.clone()),
            shared: Arc::clone(&controller.shared),
            commands: received,
        };
        // The writer ends and removes its file, and tells nobody.
        let (thread, ready) =
            capture::spawn(job, open).inspect_err(|_| controller.shared.abandon())?;
        this.threads.push(thread);
        match ready.recv_timeout(STALL) {
            Ok(Ok(washed_out)) => this.washed_out = washed_out,
            failed => {
                // Nothing was recorded: the writer removes its file and tells nobody.
                controller.shared.abandon();
                return Err(match failed {
                    Ok(Err(error)) => error.into(),
                    _ => RecordError::Thread,
                });
            }
        }
        Ok(this)
    }

    /// The file being written, `<name>.part`. It is what [`super::recover`] takes after a
    /// crash, so it belongs in the module's own list of recordings.
    pub fn part_path(&self) -> &Path {
        &self.part
    }

    /// The rate that is recorded; lower than asked for when no H.264 level takes the size.
    pub fn frame_rate(&self) -> u32 {
        self.frame_rate
    }

    pub fn controller(&self) -> Controller {
        self.controller.clone()
    }

    /// For the sound thread; used only when [`Settings::sound`] is set.
    pub fn sound(&self) -> SoundInput {
        SoundInput(Arc::clone(&self.controller.shared))
    }

    pub fn washed_out(&self) -> bool {
        self.washed_out
    }

    /// Ends the recording and waits at most `timeout` for the file and `on_end`. `false` when
    /// that was not enough; the writer then goes on by itself and calls `on_end` when done.
    pub fn finish(mut self, reason: StopReason, timeout: Duration) -> bool {
        let done = self.end(reason, timeout);
        // Dropping must not wait a second time.
        self.threads.clear();
        done
    }

    fn end(&mut self, reason: StopReason, timeout: Duration) -> bool {
        self.controller.stop(reason);
        // The sender goes away when the writer is done.
        let done = self.finished.recv_timeout(timeout) != Err(RecvTimeoutError::Timeout);
        if done {
            for thread in self.threads.drain(..) {
                // A thread stuck in a system call is left behind: waiting has no end.
                let until = Instant::now() + JOIN;
                while !thread.is_finished() && Instant::now() < until {
                    thread::sleep(Duration::from_millis(5));
                }
                if thread.is_finished() {
                    // A panic was caught and reported inside the thread.
                    let _ = thread.join();
                }
            }
        }
        done
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        if !self.threads.is_empty() {
            self.end(StopReason::Quit, FINISH);
        }
    }
}
