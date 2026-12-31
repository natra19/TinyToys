//! The sample formats of audio devices and their conversion to stereo floats.

use super::Frame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SampleKind {
    U8,
    I16,
    /// Three bytes, packed.
    I24,
    /// Four bytes; fewer valid bits are in the upper ones.
    I32,
    F32,
    F64,
}

impl SampleKind {
    pub fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    fn decode(self, b: &[u8]) -> f32 {
        let value = match *b {
            [a] => (f32::from(a) - 128.0) / 128.0,
            [a, c] => f32::from(i16::from_le_bytes([a, c])) / 32_768.0,
            [a, c, d] => i32::from_le_bytes([0, a, c, d]) as f32 / 2_147_483_648.0,
            [a, c, d, e] if self == Self::F32 => f32::from_le_bytes([a, c, d, e]),
            [a, c, d, e] => i32::from_le_bytes([a, c, d, e]) as f32 / 2_147_483_648.0,
            [a, c, d, e, f, g, h, i] => f64::from_le_bytes([a, c, d, e, f, g, h, i]) as f32,
            _ => 0.0,
        };
        if value.is_finite() { value } else { 0.0 }
    }
}

/// Speaker positions of `WAVEFORMATEXTENSIBLE`, in the order of the channels.
const FRONT_LEFT: u32 = 0x1;
const FRONT_RIGHT: u32 = 0x2;
const FRONT_CENTRE: u32 = 0x4;
const LOW_FREQUENCY: u32 = 0x8;
const LEFT_SPEAKERS: u32 = 0x10 | 0x40 | 0x200 | 0x1000 | 0x8000;
const RIGHT_SPEAKERS: u32 = 0x20 | 0x80 | 0x400 | 0x4000 | 0x20000;
/// -3 dB.
const SIDE_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// The shape of a device's interleaved samples.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Format {
    sample: SampleKind,
    channels: u16,
    rate: u32,
    /// Speaker mask; 0 when the device does not say.
    mask: u32,
}

impl Format {
    /// `None` for a shape no device has.
    pub fn new(sample: SampleKind, channels: u16, rate: u32, mask: u32) -> Option<Self> {
        ((1..=32).contains(&channels) && (8_000..=768_000).contains(&rate)).then_some(Self {
            sample,
            channels,
            rate,
            mask,
        })
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// Bytes of one frame.
    pub fn frame_bytes(&self) -> usize {
        self.sample.bytes() * usize::from(self.channels)
    }

    /// Left and right gain of each channel. Front pairs pass, centre and surrounds are folded
    /// in at -3 dB, the low frequency channel is left out.
    fn gains(&self) -> Vec<Frame> {
        let channels = usize::from(self.channels);
        if channels == 1 {
            return vec![[1.0, 1.0]];
        }
        let mask = match self.mask {
            0 if channels == 4 => 0x33,
            0 if channels == 6 => 0x3F,
            0 if channels == 8 => 0x63F,
            0 => FRONT_LEFT | FRONT_RIGHT,
            mask => mask,
        };
        let mut speakers = (0..32).map(|bit| 1u32 << bit).filter(|s| mask & s != 0);
        (0..channels)
            .map(|_| match speakers.next() {
                Some(FRONT_LEFT) => [1.0, 0.0],
                Some(FRONT_RIGHT) => [0.0, 1.0],
                Some(LOW_FREQUENCY) | None => [0.0, 0.0],
                Some(FRONT_CENTRE) => [SIDE_GAIN, SIDE_GAIN],
                Some(s) if s & LEFT_SPEAKERS != 0 => [SIDE_GAIN, 0.0],
                Some(s) if s & RIGHT_SPEAKERS != 0 => [0.0, SIDE_GAIN],
                Some(_) => [0.5, 0.5],
            })
            .collect()
    }

    /// The whole frames in `data`; a cut one at the end is left out.
    pub fn decode(&self, data: &[u8]) -> Vec<Frame> {
        let gains = self.gains();
        let width = self.sample.bytes();
        data.chunks_exact(self.frame_bytes())
            .map(|frame| {
                let mut out = [0.0, 0.0];
                for (sample, gain) in frame.chunks_exact(width).zip(&gains) {
                    let value = self.sample.decode(sample);
                    out[0] += value * gain[0];
                    out[1] += value * gain[1];
                }
                out
            })
            .collect()
    }
}
