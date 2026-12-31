//! Pictures of the region: Windows.Graphics.Capture frames of its monitor, its part only, or GDI
//! grabs where that cannot be had. Only pictures that differ from the last one are given out.

use std::thread;
use std::time::{Duration, Instant};

use tt_core::capture::scroll::End;
use tt_core::capture::tone_map::tone_map;
use tt_core::capture::{Picture, Rect};

use super::middle;
use crate::grab::{self, FrameSource, GrabError, PixelFormat, Source};
use crate::monitors;

/// Pace of the GDI fallback, which has no events.
const GDI_PACE: Duration = Duration::from_millis(33);
/// How long the first frame of a stream may take before GDI is used instead.
const FIRST_FRAME: Duration = Duration::from_secs(1);

/// Frames of the monitor that holds the region.
struct Stream {
    source: FrameSource,
    monitor: Rect,
    /// The region within the monitor.
    inside: Rect,
    /// The SDR white level of an HDR monitor.
    white: Option<f32>,
}

pub(super) struct Frames {
    region: Rect,
    stream: Option<Stream>,
    /// The picture given out last.
    last: Option<Picture>,
    grabbed: Option<Instant>,
}

impl Frames {
    /// Must be used on the thread that made it.
    pub(super) fn new(region: Rect) -> Self {
        Self {
            region,
            stream: stream(region),
            last: None,
            grabbed: None,
        }
    }

    /// The newest picture that differs from the last one, waiting at most `wait`.
    pub(super) fn next(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
        let deadline = Instant::now() + wait;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let picture = if self.stream.is_some() {
                self.streamed(left)?
            } else {
                self.grab(left)?
            };
            if let Some(picture) = picture
                && self.last.as_ref() != Some(&picture)
            {
                self.last = Some(picture.clone());
                return Ok(Some(picture));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
        }
    }

    fn streamed(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(None);
        };
        let first = self.last.is_none();
        let frame = match stream.source.next(if first { FIRST_FRAME } else { wait }) {
            Ok(Some(frame)) => frame,
            Ok(None) if !first => return Ok(None),
            Err(GrabError::Closed) => return Err(End::DisplayChanged),
            // No frame at all, or a lost device: GDI takes over.
            Ok(None) | Err(_) => {
                self.stream = None;
                return Ok(None);
            }
        };
        if (frame.width(), frame.height()) != (stream.monitor.width, stream.monitor.height) {
            return Err(End::DisplayChanged);
        }
        let area = stream.inside;
        let white = stream.white;
        let Ok(data) = frame.read_area(area) else {
            self.stream = None;
            return Ok(None);
        };
        picture(data, area.width, area.height, white)
            .map(Some)
            .ok_or(End::SourceFailed)
    }

    fn grab(&mut self, wait: Duration) -> Result<Option<Picture>, End> {
        if let Some(last) = self.grabbed {
            let due = GDI_PACE.saturating_sub(last.elapsed());
            if due > wait {
                thread::sleep(wait);
                return Ok(None);
            }
            thread::sleep(due);
        }
        self.grabbed = Some(Instant::now());
        grab::region(self.region)
            .map(Some)
            // A locked session or the secure desktop.
            .map_err(|_| End::SourceFailed)
    }
}

/// `None` when the region is not within one monitor or this Windows cannot capture.
fn stream(region: Rect) -> Option<Stream> {
    let at = middle(region);
    let monitor = monitors::displays()
        .ok()?
        .iter()
        .map(|d| crate::frozen::pixels::to_core(d.monitor.bounds))
        .find(|m| m.contains(at))?;
    if monitor.intersect(region) != Some(region) {
        return None;
    }
    // An HDR monitor is read in its own format and tone mapped, as the frozen screen is.
    let white = grab::monitor_colour(at)
        .ok()
        .filter(|c| c.hdr)
        .map(|c| c.sdr_white);
    let format = match white {
        Some(_) => PixelFormat::Float16,
        None => PixelFormat::Bgra8,
    };
    let source = FrameSource::start(Source::Monitor(at), format, false).ok()?;
    let inside = region.translated(
        monitor.origin.x.saturating_neg(),
        monitor.origin.y.saturating_neg(),
    );
    Some(Stream {
        source,
        monitor,
        inside,
        white,
    })
}

/// The opaque picture of the bytes read from a frame: scRGB with `white`, else BGRA.
pub(super) fn picture(
    mut data: Vec<u8>,
    width: u32,
    height: u32,
    white: Option<f32>,
) -> Option<Picture> {
    if let Some(white) = white {
        return tone_map(width, height, &data, white).ok();
    }
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel[3] = 255;
    }
    Picture::new(width, height, data)
}
