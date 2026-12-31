//! Turns captured frames into the pictures of the video: which one, when, and what time it gets.

use std::sync::Arc;
use std::time::Duration;

use tt_core::capture::Rect;
use tt_core::capture::record::clicks::Clicks;
use tt_core::capture::record::timeline::{Emit, Pacer, Timeline};

use super::convert::Render;
use super::feed::Shot;
use super::muxer::Picture;
use crate::grab::GrabError;

/// Why no more pictures can be made.
#[derive(Debug)]
pub(crate) enum Broken {
    /// The monitor changed its size.
    Display,
    Capture(GrabError),
}

pub(crate) struct Producer<S: Shot, R: Render> {
    converter: R,
    pacer: Pacer,
    /// Size every frame has to have, and the recorded part of it.
    frame: (u32, u32),
    area: Rect,
    /// The newest frame that is not written yet.
    waiting: Option<S>,
    /// The pixels of the last frame read, and what was made of them.
    pixels: Vec<u8>,
    nv12: Option<Arc<Vec<u8>>>,
    pub(crate) clicks: Clicks,
    drawn: Vec<(i32, i32)>,
    /// A picture is wanted at once after a pause.
    resumed: bool,
}

impl<S: Shot, R: Render> Producer<S, R> {
    pub(crate) fn new(converter: R, frame_rate: u32, frame: (u32, u32), area: Rect) -> Self {
        Self {
            converter,
            pacer: Pacer::new(frame_rate),
            frame,
            area,
            waiting: None,
            pixels: Vec::new(),
            nv12: None,
            clicks: Clicks::default(),
            drawn: Vec::new(),
            resumed: false,
        }
    }

    pub(crate) fn offer(&mut self, shot: S) -> Result<(), Broken> {
        if shot.size() != self.frame {
            return Err(Broken::Display);
        }
        self.waiting = Some(shot);
        Ok(())
    }

    pub(crate) fn resume(&mut self) {
        self.pacer.restart();
        self.resumed = true;
    }

    /// How long the capture may be waited for before [`Self::tick`] has something to do.
    pub(crate) fn idle(&self, now: Option<Duration>, most: Duration) -> Duration {
        match now {
            Some(now) if self.waiting.is_some() => self.pacer.due().saturating_sub(now).min(most),
            _ => most,
        }
    }

    /// The picture to write at `now`, if one is due. `timeline` is not paused.
    pub(crate) fn tick(
        &mut self,
        timeline: &Timeline,
        now: Duration,
    ) -> Result<Option<Picture>, Broken> {
        let Some(stamp) = timeline.stamp(now) else {
            return Ok(None);
        };
        let rings = self.clicks.shown(now);
        let redraw = rings != self.drawn && !self.pixels.is_empty();
        let emit = match self.pacer.decide(stamp, self.waiting.is_some() || redraw) {
            Emit::Nothing if self.resumed && self.nv12.is_some() => Emit::Repeat,
            other => other,
        };
        let time = match emit {
            Emit::Nothing => return Ok(None),
            Emit::Repeat => stamp,
            Emit::Fresh => {
                let mut time = stamp;
                if let Some(shot) = self.waiting.take() {
                    // A frame from before the pause or the start is shown as of now.
                    time = timeline.stamp(shot.time()).unwrap_or(stamp);
                    self.pixels = shot.read(self.area).map_err(Broken::Capture)?;
                }
                let nv12 = self
                    .converter
                    .convert(&self.pixels, &rings)
                    .map_err(Broken::Capture)?;
                self.nv12 = Some(Arc::new(nv12));
                self.drawn = rings;
                time
            }
        };
        self.resumed = false;
        Ok(self.nv12.clone().map(|nv12| Picture {
            nv12,
            time: self.pacer.wrote(time),
        }))
    }
}
