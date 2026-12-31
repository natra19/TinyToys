//! The part of a recording that is kept, the position, and how they are written. Pure.

use std::time::Duration;

use tt_win::record::read::{Info, ReadError};

/// Logical pixels either side of a grip that take hold of it.
const REACH: f32 = 12.0;

/// What a press on the timeline took hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grab {
    Start,
    End,
    Position,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Cut {
    pub duration: Duration,
    /// About the time one frame shows.
    pub frame: Duration,
    keys: Vec<Duration>,
    /// Always a key frame: where the copy really starts.
    pub start: Duration,
    pub end: Duration,
    pub at: Duration,
}

impl Cut {
    pub(crate) fn new(info: &Info) -> Self {
        let frames = u32::try_from(info.frames.max(1)).unwrap_or(u32::MAX);
        Self {
            duration: info.duration,
            frame: (info.duration / frames).max(Duration::from_millis(1)),
            keys: info.key_frames.clone(),
            start: Duration::ZERO,
            end: info.duration,
            at: Duration::ZERO,
        }
    }

    /// The start moves back to the key frame at or before `wanted`, and stays before the end.
    pub(crate) fn set_start(&mut self, wanted: Duration) {
        let latest = wanted.min(self.end.saturating_sub(self.frame));
        self.start = self
            .keys
            .iter()
            .copied()
            .take_while(|key| *key <= latest)
            .last()
            .unwrap_or_default();
    }

    /// The end is kept to the frame.
    pub(crate) fn set_end(&mut self, wanted: Duration) {
        let earliest = (self.start + self.frame).min(self.duration);
        self.end = wanted.clamp(earliest, self.duration);
    }

    pub(crate) fn length(&self) -> Duration {
        self.end.saturating_sub(self.start)
    }

    /// The time of the last frame that is kept.
    pub(crate) fn last(&self) -> Duration {
        self.end.saturating_sub(self.frame).max(self.start)
    }

    /// Where `Play` begins: here, or the start when the position is outside the kept part.
    pub(crate) fn play_from(&self) -> Duration {
        let inside = self.at >= self.start && self.at + self.frame < self.end;
        if inside { self.at } else { self.start }
    }

    pub(crate) fn fraction(&self, time: Duration) -> f32 {
        if self.duration.is_zero() {
            return 0.0;
        }
        (time.as_secs_f64() / self.duration.as_secs_f64()).clamp(0.0, 1.0) as f32
    }

    pub(crate) fn time_at(&self, x: f32, width: f32) -> Duration {
        let part = if width > 0.0 {
            f64::from(x) / f64::from(width)
        } else {
            0.0
        };
        // to the millisecond: finer than any frame, and free of rounding crumbs
        let time = self.duration.mul_f64(part.clamp(0.0, 1.0));
        Duration::from_millis((time.as_secs_f64() * 1000.0).round() as u64).min(self.duration)
    }

    /// The nearer grip within reach, else the position.
    pub(crate) fn grab(&self, x: f32, width: f32) -> Grab {
        let start = (x - self.fraction(self.start) * width).abs();
        let end = (x - self.fraction(self.end) * width).abs();
        if start.min(end) > REACH {
            Grab::Position
        } else if start < end || (start == end && x < width / 2.0) {
            Grab::Start
        } else {
            Grab::End
        }
    }

    /// What the window says about where a cut can be.
    pub(crate) fn snap_note(&self) -> String {
        let ends = self.keys.iter().skip(1).chain([&self.duration]);
        let widest = self
            .keys
            .iter()
            .zip(ends)
            .map(|(from, to)| to.saturating_sub(*from))
            .max()
            .unwrap_or_default();
        if self.keys.len() < 2 && self.duration > Duration::from_millis(1100) {
            return "This video can only be cut at its start.".to_owned();
        }
        // up to a tenth over a second is a second
        let seconds = (widest.as_secs_f64() - 0.1).max(1.0);
        let seconds = (seconds * 10.0).ceil() / 10.0;
        format!("Cuts snap to key frames, up to {seconds} s apart.")
    }
}

/// `0:12.4`, and `1:02:03.0` from an hour on.
pub(crate) fn clock(time: Duration) -> String {
    let tenths = time.as_millis() / 100;
    let (s, t) = (tenths / 10, tenths % 10);
    if s >= 3600 {
        format!("{}:{:02}:{:02}.{t}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}.{t}", s / 60, s % 60)
    }
}

/// Why the recording cannot be shown.
pub(crate) fn open_error(error: &ReadError) -> &'static str {
    match error {
        ReadError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            "The file was moved or deleted."
        }
        ReadError::Io(_) => "The file couldn\u{2019}t be read.",
        ReadError::NotAnMp4 | ReadError::Damaged => "The file is damaged or isn\u{2019}t an MP4.",
        ReadError::TooLarge => "This video is too long or too large to trim.",
        ReadError::DiskFull => {
            "The disk is full. Opening a recording needs room for a temporary copy."
        }
        ReadError::NoMediaFoundation => {
            "Trimming needs the Media Feature Pack. Install it from Windows Settings."
        }
        ReadError::FileTooLarge
        | ReadError::EmptyRange
        | ReadError::Cancelled
        | ReadError::Media(_) => "Windows couldn\u{2019}t read this video.",
    }
}

/// Why no copy was made.
pub(crate) fn save_error(error: &ReadError) -> &'static str {
    match error {
        ReadError::DiskFull => "Not saved: the disk is full.",
        ReadError::FileTooLarge => "Not saved: the file is too large for this drive.",
        ReadError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            "Not saved: the file was moved or deleted."
        }
        ReadError::NotAnMp4 | ReadError::Damaged => "Not saved: the file is damaged.",
        ReadError::EmptyRange => "Choose a start before the end.",
        ReadError::Io(_) => "Not saved: the folder can\u{2019}t be written.",
        ReadError::NoMediaFoundation
        | ReadError::TooLarge
        | ReadError::Cancelled
        | ReadError::Media(_) => "Windows couldn\u{2019}t write the copy.",
    }
}
