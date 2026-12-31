//! The recorder and the sound capture behind two small traits, and the real ones.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tt_core::capture::Rect;
use tt_core::capture::record::stop::{Limits, StopReason};
use tt_win::grab::GrabError;
use tt_win::record::audio::{SoundCapture, SoundError, SoundEvent, SoundStatus, Sources};
use tt_win::record::video::{self, Controller, Kept, Outcome, RecordError, Recorder};

use super::gif::{Gif, Slot};
use super::ledger::{Entry, Ledger};

/// Longest the file is waited for when a recording is finished.
pub(crate) const FINISH: Duration = Duration::from_secs(10);

/// What is recorded into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Format {
    Mp4,
    /// The pictures wait in `temp` until they are encoded.
    Gif {
        temp: PathBuf,
    },
}

/// One recording to make.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Order {
    pub format: Format,
    pub region: Rect,
    pub folder: PathBuf,
    pub name: String,
    pub frame_rate: u32,
    pub system: bool,
    pub microphone: bool,
    pub clicks: bool,
}

/// What a running recording tells, from its own threads.
pub(crate) enum Report {
    /// A sound source was lost.
    Sound(SoundStatus),
    /// The sound thread failed.
    SoundFailed,
    Ended(Outcome),
    /// A GIF recording ended; its pictures are still to be encoded.
    GifEnded(Gif),
}

pub(crate) type Post = Arc<dyn Fn(Report) + Send + Sync>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Status {
    pub elapsed: Duration,
    pub dropped: u64,
    pub saving_slowly: bool,
}

/// What a finish that was waited for came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Finished {
    Saved,
    /// Left as a part file, or nothing was recorded.
    NotSaved,
    /// Still being written.
    Unknown,
}

/// A running recording. Dropping it ends it as `Quit`.
pub(crate) trait Take: Send {
    fn pause(&self);
    fn resume(&self);
    fn status(&self) -> Status;
    fn washed_out(&self) -> bool;
    /// Where the pictures of a GIF appear when it ends; `None` for an MP4.
    fn gif(&self) -> Option<Slot> {
        None
    }
    /// Closes the sound devices, then ends the file; blocks, at most about [`FINISH`].
    fn finish(self: Box<Self>, reason: StopReason) -> Finished;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartError {
    NoMediaFoundation,
    TooSmall,
    OneScreen,
    NoSpace,
    Folder,
    OldWindows,
    /// The microphone cannot be used: back to the setup bar.
    Microphone,
    Failed,
}

/// Makes recordings. `start` blocks: never call it on the UI thread.
pub(crate) trait Studio: Send + Sync {
    fn available(&self) -> bool;
    fn start(&self, order: &Order, post: Post) -> Result<Box<dyn Take>, StartError>;
}

pub(crate) struct LiveStudio {
    pub(crate) ledger: Ledger,
}

struct LiveTake {
    /// First: the sound ends before the recorder does.
    sound: Option<SoundCapture>,
    recorder: Recorder,
    controller: Controller,
    /// Whether a file was saved, once the recorder has said.
    saved: Arc<Mutex<Option<bool>>>,
    /// Set for a GIF.
    gif: Option<Slot>,
}

impl Take for LiveTake {
    fn pause(&self) {
        self.controller.pause();
    }

    fn resume(&self) {
        self.controller.resume();
    }

    fn status(&self) -> Status {
        let status = self.controller.status();
        Status {
            elapsed: status.elapsed,
            dropped: status.dropped,
            saving_slowly: status.saving_slowly,
        }
    }

    fn washed_out(&self) -> bool {
        self.recorder.washed_out()
    }

    fn gif(&self) -> Option<Slot> {
        self.gif.clone()
    }

    fn finish(self: Box<Self>, reason: StopReason) -> Finished {
        let Self {
            sound,
            recorder,
            saved,
            ..
        } = *self;
        drop(sound);
        if !recorder.finish(reason, FINISH) {
            tracing::warn!("the recording is still being written");
            return Finished::Unknown;
        }
        match *saved.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(true) => Finished::Saved,
            Some(false) => Finished::NotSaved,
            None => Finished::Unknown,
        }
    }
}

fn start_error(error: &RecordError) -> StartError {
    tracing::warn!(%error, "no recording");
    match error {
        RecordError::NoMediaFoundation => StartError::NoMediaFoundation,
        RecordError::TooSmall => StartError::TooSmall,
        RecordError::OneScreen => StartError::OneScreen,
        RecordError::NotEnoughSpace => StartError::NoSpace,
        RecordError::Folder(_) => StartError::Folder,
        RecordError::Capture(GrabError::Unsupported) => StartError::OldWindows,
        RecordError::Capture(_) | RecordError::Encoder(_) | RecordError::Thread => {
            StartError::Failed
        }
    }
}

impl Studio for LiveStudio {
    fn available(&self) -> bool {
        video::available()
    }

    fn start(&self, order: &Order, post: Post) -> Result<Box<dyn Take>, StartError> {
        if let Format::Gif { temp } = &order.format {
            return start_gif(order, temp, post);
        }
        if !video::available() {
            return Err(StartError::NoMediaFoundation);
        }
        prepare(order)?;
        let sound = if order.system || order.microphone {
            let sources = Sources {
                system: order.system,
                microphone: order.microphone,
            };
            let events = Arc::clone(&post);
            let opened = SoundCapture::open(sources, move |event| match event {
                SoundEvent::Changed(status) => events(Report::Sound(status)),
                SoundEvent::Failed => events(Report::SoundFailed),
            });
            Some(opened.map_err(|error| {
                tracing::warn!(%error, "no sound");
                match error {
                    SoundError::Microphone(_) => StartError::Microphone,
                    SoundError::Thread => StartError::Failed,
                }
            })?)
        } else {
            None
        };
        let settings = settings(order, sound.is_some());
        let entry = Entry::new(self.ledger.clone());
        let ended = entry.clone();
        let saved = Arc::new(Mutex::new(None));
        let told = Arc::clone(&saved);
        let recorder = Recorder::start(settings, move |outcome| {
            // Here and not on the UI thread, which may be gone when the app quits.
            ended.ended(matches!(outcome.kept, Kept::Part(_)));
            *told.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(matches!(outcome.kept, Kept::Saved { .. }));
            post(Report::Ended(outcome));
        })
        .map_err(|error| start_error(&error))?;
        entry.started(recorder.part_path());
        if let Some(sound) = &sound {
            sound.begin(recorder.sound());
        }
        let controller = recorder.controller();
        Ok(Box::new(LiveTake {
            sound,
            recorder,
            controller,
            saved,
            gif: None,
        }))
    }
}

/// The overlay and the countdown have just closed: they must be off the screen. The folder
/// of the file must be there.
fn prepare(order: &Order) -> Result<(), StartError> {
    if !tt_win::compose::flush(Duration::from_millis(250)) {
        tracing::debug!("the compositor did not confirm in time");
    }
    std::fs::create_dir_all(&order.folder).map_err(|error| {
        tracing::warn!(%error, "no recordings folder");
        StartError::Folder
    })
}

fn settings(order: &Order, sound: bool) -> video::Settings {
    video::Settings {
        folder: order.folder.clone(),
        name: order.name.clone(),
        frame_rate: order.frame_rate,
        region: order.region,
        cursor: order.clicks,
        clicks: order.clicks,
        sound,
        limits: Limits::default(),
    }
}

/// A GIF needs neither Media Foundation nor a sound device, and leaves nothing to recover.
fn start_gif(order: &Order, temp: &Path, post: Post) -> Result<Box<dyn Take>, StartError> {
    prepare(order)?;
    let slot = Slot::default();
    let filled = slot.clone();
    let recorder = Recorder::start_gif(settings(order, false), temp, move |outcome| {
        post(Report::GifEnded(Gif::new(outcome, &filled)));
    })
    .map_err(|error| start_error(&error))?;
    let controller = recorder.controller();
    Ok(Box::new(LiveTake {
        sound: None,
        recorder,
        controller,
        saved: Arc::default(),
        gif: Some(slot),
    }))
}
