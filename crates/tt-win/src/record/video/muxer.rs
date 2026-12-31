//! Gives each picture its duration, leaves pictures out when the encoder falls behind and
//! keeps a sound track from falling behind the video.

use std::sync::Arc;
use std::time::Duration;

use tt_core::capture::record::plan::backlog_limit;
use tt_core::capture::record::timeline::KEY_INTERVAL;

use super::{SOUND_CHANNELS, SOUND_RATE};

/// Shortest duration a picture gets.
const SHORTEST: Duration = Duration::from_millis(1);

/// Longest a sound track may stay behind the video before silence fills it. The file sink
/// writes neither to the file until both have come that far, and a track without any sample
/// makes a file that `Finalize` accepts and nothing opens.
const SOUND_LAG: Duration = Duration::from_secs(2);

/// 10 ms of silence.
const SILENCE: [i16; (SOUND_RATE / 100 * SOUND_CHANNELS) as usize] =
    [0; (SOUND_RATE / 100 * SOUND_CHANNELS) as usize];
const SILENCE_LENGTH: Duration = Duration::from_millis(10);

/// Where the encoded file goes; [`super::writer::Mp4Writer`], or a fake in tests.
pub(crate) trait Sink {
    fn picture(
        &mut self,
        nv12: &[u8],
        time: Duration,
        duration: Duration,
        key: bool,
    ) -> windows::core::Result<()>;
    fn sound(&mut self, samples: &[i16], time: Duration) -> windows::core::Result<()>;
    /// Whether the file has a sound track.
    fn sound_track(&self) -> bool {
        false
    }
    /// Pictures handed over and not yet encoded.
    fn backlog(&self) -> u64;
    fn finish(&mut self) -> windows::core::Result<()>;
}

/// One picture of the video.
#[derive(Debug, Clone)]
pub(crate) struct Picture {
    pub(crate) nv12: Arc<Vec<u8>>,
    /// Media time.
    pub(crate) time: Duration,
}

/// A picture is held until the next one says how long it lasted.
pub(crate) struct Muxer {
    sink: Box<dyn Sink>,
    held: Option<Picture>,
    last_key: Option<Duration>,
    /// Set after a pause.
    key_wanted: bool,
    /// The next picture is the first after a pause.
    joins: bool,
    pub(crate) written: u64,
    pub(crate) dropped: u64,
    /// End of the video written so far.
    pub(crate) end: Duration,
    /// End of the sound written so far.
    sound_end: Duration,
    /// End of the last silence filled in; sound from before it comes too late.
    silent_until: Duration,
}

impl Muxer {
    pub(crate) fn new(sink: Box<dyn Sink>) -> Self {
        Self {
            sink,
            held: None,
            last_key: None,
            key_wanted: false,
            joins: false,
            written: 0,
            dropped: 0,
            end: Duration::ZERO,
            sound_end: Duration::ZERO,
            silent_until: Duration::ZERO,
        }
    }

    pub(crate) fn picture(&mut self, picture: Picture) -> windows::core::Result<()> {
        // The held one then simply lasts longer.
        if self.sink.backlog() > backlog_limit(picture.nv12.len()) {
            self.dropped += 1;
            return Ok(());
        }
        self.flush(picture.time)?;
        let mut picture = picture;
        // The file sink stores lengths only and closes any gap, which would move the sound
        // against the video: the first picture after a pause starts where the last one ended.
        if std::mem::take(&mut self.joins) {
            picture.time = self.end;
        }
        self.held = Some(picture);
        Ok(())
    }

    pub(crate) fn sound(&mut self, samples: &[i16], time: Duration) -> windows::core::Result<()> {
        // The sink keeps lengths only: what silence already covers would move the rest.
        let frames = |length: Duration| (length.as_secs_f64() * f64::from(SOUND_RATE)) as usize;
        let late = frames(self.silent_until.saturating_sub(time));
        let Some(samples) = samples.get(late * SOUND_CHANNELS as usize..) else {
            return Ok(());
        };
        if samples.is_empty() {
            return Ok(());
        }
        let time = time.max(self.silent_until);
        let count = samples.len() as u64 / u64::from(SOUND_CHANNELS);
        let length = Duration::from_nanos(count * 1_000_000_000 / u64::from(SOUND_RATE));
        self.sound_end = time + length;
        self.sink.sound(samples, time)
    }

    fn silence(&mut self, until: Duration) -> windows::core::Result<()> {
        while self.sound_end < until {
            self.sink.sound(&SILENCE, self.sound_end)?;
            self.sound_end += SILENCE_LENGTH;
            self.silent_until = self.sound_end;
        }
        Ok(())
    }

    /// A pause begins at `at`.
    pub(crate) fn cut(&mut self, at: Duration) -> windows::core::Result<()> {
        self.flush(at)?;
        self.key_wanted = true;
        self.joins = true;
        Ok(())
    }

    /// Writes the last picture, to last until `end` but at least `shortest`, and closes the
    /// file.
    pub(crate) fn finish(
        &mut self,
        end: Duration,
        shortest: Duration,
    ) -> windows::core::Result<()> {
        let end = self
            .held
            .as_ref()
            .map_or(end, |held| end.max(held.time + shortest));
        let flushed = self.flush(end);
        // A track that never got a sample is silent for the whole video.
        let quiet = if self.sink.sound_track() && self.sound_end.is_zero() {
            self.silence(self.end.max(SILENCE_LENGTH))
        } else {
            Ok(())
        };
        // Close also after a failed write: what is in the file stays.
        flushed.and(quiet).and(self.sink.finish())
    }

    fn flush(&mut self, until: Duration) -> windows::core::Result<()> {
        let Some(held) = self.held.take() else {
            return Ok(());
        };
        let duration = until.saturating_sub(held.time).max(SHORTEST);
        let key = self.key_wanted
            || self
                .last_key
                .is_none_or(|last| held.time >= last + KEY_INTERVAL);
        self.sink.picture(&held.nv12, held.time, duration, key)?;
        if key {
            self.last_key = Some(held.time);
            self.key_wanted = false;
        }
        self.written += 1;
        self.end = held.time + duration;
        if self.sink.sound_track() {
            self.silence(self.end.saturating_sub(SOUND_LAG))?;
        }
        Ok(())
    }
}
