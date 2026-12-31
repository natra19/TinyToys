//! Starting a GIF recording: the same threads, with the pictures kept as they are.

use std::path::Path;

use tt_core::capture::gif::{FRAME_RATE, MAX_LENGTH};
use tt_core::capture::record::stop::StopReason;
use tt_core::capture::temp_names::{GIF_PREFIX, GIF_SUFFIX};

use super::{Plan, Recorder, monitor_of};
use crate::grab::GrabError;
use crate::grab::{self, FrameSource, PixelFormat, Source};
use crate::record::gif::GifFrames;
use crate::record::gif::sink::GifSink;
use crate::record::video::convert::{Plain, Render};
use crate::record::video::feed::Feed;
use crate::record::video::muxer::Sink;
use crate::record::video::writer::Format;
use crate::record::video::{Kept, Outcome, RecordError, Settings, clock};
use tt_core::capture::record::plan::Sizes;

/// How a GIF recording ended.
#[derive(Debug)]
pub struct GifOutcome {
    pub reason: StopReason,
    /// What [`GifFrames::encode`] makes the file of; `None` when discarded or nothing was
    /// recorded.
    pub frames: Option<GifFrames>,
    pub duration: std::time::Duration,
    pub dropped: u64,
}

impl From<Outcome> for GifOutcome {
    fn from(outcome: Outcome) -> Self {
        Self {
            reason: outcome.reason,
            frames: match outcome.kept {
                Kept::Part(path) => Some(GifFrames::new(path)),
                Kept::Saved { .. } | Kept::Nothing => None,
            },
            duration: outcome.duration.min(MAX_LENGTH),
            dropped: outcome.dropped,
        }
    }
}

impl Recorder {
    /// Records the pictures of a GIF into a temporary file in `temp`; no Media Foundation and
    /// no sound. `settings.folder` is where the GIF will go (for the disk space checks);
    /// `name`, `sound` and `frame_rate` are not used. The recording ends by itself after
    /// [`MAX_LENGTH`] with [`StopReason::TimeLimit`]. Everything else is as for
    /// [`Recorder::start`].
    pub fn start_gif(
        settings: Settings,
        temp: &Path,
        on_end: impl FnOnce(GifOutcome) + Send + 'static,
    ) -> Result<Self, RecordError> {
        let monitor = monitor_of(&settings)?;
        let plan = Plan::new(&settings, monitor);
        let source = Source::Monitor(settings.region.origin);
        let (cursor, origin) = (settings.cursor, settings.region.origin);
        let hdr = grab::monitor_colour(origin)
            .ok()
            .filter(|colour| colour.hdr);
        let open = move |sizes: Sizes| {
            let mut washed_out = false;
            if let Some(colour) = hdr {
                match FrameSource::start(source, PixelFormat::Float16, cursor) {
                    Ok(feed) => {
                        return Ok((feed, Plain::hdr(sizes.crop, colour.sdr_white), false));
                    }
                    Err(_) => washed_out = true,
                }
            }
            let feed = FrameSource::start(source, PixelFormat::Bgra8, cursor)?;
            Ok((feed, Plain::bgra(sizes.crop), washed_out))
        };
        Self::launch_gif(settings, temp, plan, open, on_end)
    }

    /// The same with the pictures given from outside.
    pub(crate) fn launch_gif<F: Feed + 'static, R: Render + 'static>(
        mut settings: Settings,
        temp: &Path,
        plan: Plan,
        open: impl FnOnce(Sizes) -> Result<(F, R, bool), GrabError> + Send + 'static,
        on_end: impl FnOnce(GifOutcome) + Send + 'static,
    ) -> Result<Self, RecordError> {
        settings.sound = false;
        settings.frame_rate = FRAME_RATE;
        let limit = settings.limits.duration.unwrap_or(MAX_LENGTH);
        settings.limits.duration = Some(limit.min(MAX_LENGTH));
        std::fs::create_dir_all(temp)?;
        let frames = temp.join(format!(
            "{GIF_PREFIX}{}-{}{GIF_SUFFIX}",
            std::process::id(),
            clock().as_nanos()
        ));
        let sink = |path: &Path, _: &Format, crop| {
            let sink = GifSink::create(path, crop)?;
            Ok((Box::new(sink) as Box<dyn Sink>, false))
        };
        let on_end = Box::new(move |outcome: Outcome| on_end(outcome.into()));
        Self::launch_raw(settings, frames, plan, open, sink, on_end)
    }
}
