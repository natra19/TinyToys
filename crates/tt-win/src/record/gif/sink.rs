//! Takes the pictures of a recording in place of the video file.

use std::io;
use std::path::Path;
use std::time::Duration;

use tt_core::capture::gif::scale::Scaler;
use tt_core::capture::gif::{MAX_LENGTH, MIN_DELAY, output_size};

use super::store::Writer;
use crate::record::video::muxer::Sink;

struct Held {
    rgb: Vec<u8>,
    start: Duration,
    end: Duration,
}

/// Scales BGRA pictures and stores those that differ; an equal one lengthens the one before.
pub(crate) struct GifSink {
    scaler: Scaler,
    store: Writer,
    held: Option<Held>,
}

impl GifSink {
    /// `from` is the size of the pictures to come; the file at `path` must not exist.
    pub(crate) fn create(path: &Path, from: (u32, u32)) -> io::Result<Self> {
        let scaler = Scaler::new(from, output_size(from.0, from.1));
        let store = Writer::create(path, scaler.size())?;
        Ok(Self {
            scaler,
            store,
            held: None,
        })
    }

    fn take(&mut self, bgra: &[u8], start: Duration, end: Duration) -> io::Result<()> {
        // No room left for the shortest delay a player shows.
        if start + Duration::from_millis(u64::from(MIN_DELAY) * 10) > MAX_LENGTH {
            return Ok(());
        }
        let end = end.min(MAX_LENGTH);
        let rgb = self.scaler.scale(bgra).ok_or(io::ErrorKind::InvalidInput)?;
        match &mut self.held {
            Some(held) if held.rgb == rgb => held.end = end,
            _ => {
                if let Some(held) = self.held.replace(Held { rgb, start, end }) {
                    self.store.push(held.rgb, held.start, held.end)?;
                }
            }
        }
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        if let Some(held) = self.held.take() {
            self.store.push(held.rgb, held.start, held.end)?;
        }
        self.store.finish()
    }
}

impl Sink for GifSink {
    fn picture(
        &mut self,
        bgra: &[u8],
        time: Duration,
        duration: Duration,
        _key: bool,
    ) -> windows::core::Result<()> {
        Ok(self.take(bgra, time, time + duration)?)
    }

    fn sound(&mut self, _samples: &[i16], _time: Duration) -> windows::core::Result<()> {
        Ok(())
    }

    fn backlog(&self) -> u64 {
        0
    }

    fn finish(&mut self) -> windows::core::Result<()> {
        Ok(self.close()?)
    }
}
