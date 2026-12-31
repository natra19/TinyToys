//! The mixed stream of a recording: system sound and microphone in, 16-bit stereo out, without
//! a gap from its start.

use std::time::Duration;

use super::resample::Resampler;
use super::track::Track;
use super::{Format, Frame, RATE};

/// Longest block handed out.
pub const MAX_BLOCK: usize = 4_800;
/// Below this the sum passes unchanged; above it is rounded off towards full scale.
const KNEE: f32 = 0.9;
/// A device time further ahead of now than this is nonsense.
const AHEAD: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    System,
    Microphone,
}

/// What a device delivered.
#[derive(Debug, Clone, Copy)]
pub struct Packet<'a> {
    /// When the first frame was captured; `None` when the device's time cannot be used.
    pub time: Option<Duration>,
    /// The device says frames are missing before this packet.
    pub broken: bool,
    pub frames: usize,
    /// Interleaved samples in the source's format; `None` for silence.
    pub data: Option<&'a [u8]>,
}

struct Input {
    format: Format,
    resampler: Option<Resampler>,
    track: Track,
}

pub struct SoundStream {
    origin: Duration,
    /// Frames handed out.
    done: u64,
    inputs: [Option<Input>; 2],
}

fn frames_in(time: Duration) -> i64 {
    ((time.as_nanos() * u128::from(RATE) + 500_000_000) / 1_000_000_000) as i64
}

fn time_of(frames: u64) -> Duration {
    Duration::from_nanos((u128::from(frames) * 1_000_000_000 / u128::from(RATE)) as u64)
}

/// Soft clipping: continuous in value and slope at the knee, never beyond full scale.
fn limit(x: f32) -> i16 {
    let size = x.abs();
    let size = if size <= KNEE {
        size
    } else {
        KNEE + (1.0 - KNEE) * ((size - KNEE) / (1.0 - KNEE)).tanh()
    };
    // `as` turns a NaN into 0.
    (size.copysign(x) * 32_767.0).round() as i16
}

impl SoundStream {
    /// A stream that starts at `origin`.
    pub fn new(origin: Duration) -> Self {
        Self {
            origin,
            done: 0,
            inputs: [None, None],
        }
    }

    /// A source appears, or comes back with another format. What it had delivered is kept.
    pub fn connect(&mut self, source: Source, format: Format) {
        let slot = &mut self.inputs[source as usize];
        let mut track = slot.take().map(|input| input.track).unwrap_or_else(|| {
            let mut track = Track::default();
            // It is mixed from here on.
            track.mix(&mut vec![[0.0, 0.0]; self.done as usize]);
            track
        });
        track.interrupted();
        let resampler = (format.rate() != RATE).then(|| Resampler::new(format.rate()));
        *slot = Some(Input {
            format,
            resampler,
            track,
        });
    }

    /// `now` is when the packet was read.
    pub fn packet(&mut self, source: Source, packet: Packet<'_>, now: Duration) {
        let Some(input) = &mut self.inputs[source as usize] else {
            return;
        };
        let decoded = match packet.data {
            Some(data) => input.format.decode(data),
            None => vec![[0.0, 0.0]; packet.frames],
        };
        let time = packet.time.filter(|&time| time <= now + AHEAD);
        let (frames, offset) = match &mut input.resampler {
            Some(resampler) => {
                if packet.broken {
                    resampler.reset();
                }
                let mut out = Vec::new();
                let offset = resampler.process(&decoded, &mut out);
                (out, offset)
            }
            None => (decoded, 0.0),
        };
        let at = time.map(|time| {
            let since = if time >= self.origin {
                frames_in(time - self.origin)
            } else {
                -frames_in(self.origin - time)
            };
            since + (offset * f64::from(RATE)).round() as i64
        });
        input.track.push(at, &frames, packet.broken);
    }

    /// Hands out everything up to `until` in blocks, with silence where no source delivered.
    /// Each block comes with the time of its first frame and interleaved samples.
    pub fn drain(&mut self, until: Duration, mut take: impl FnMut(Duration, &[i16])) {
        let end = frames_in(until.saturating_sub(self.origin)).max(0) as u64;
        while self.done < end {
            let length = (end - self.done).min(MAX_BLOCK as u64) as usize;
            let mut mix: Vec<Frame> = vec![[0.0, 0.0]; length];
            for input in self.inputs.iter_mut().flatten() {
                input.track.mix(&mut mix);
            }
            let samples: Vec<i16> = mix.iter().flatten().map(|&x| limit(x)).collect();
            take(self.origin + time_of(self.done), &samples);
            self.done += length as u64;
        }
    }
}
