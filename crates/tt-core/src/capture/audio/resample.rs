//! Rate conversion to [`RATE`] with a windowed sinc filter (Kaiser window), table driven, with
//! linear interpolation between phases. The position is kept as a fraction of whole numbers, so
//! it never drifts.

use std::f64::consts::PI;

use super::{Frame, RATE};

/// Zero crossings of the sinc on each side.
const ZEROS: f64 = 32.0;
/// The pass band's edge as a share of the lower Nyquist frequency.
const CUTOFF: f64 = 0.93;
/// About -90 dB side lobes.
const BETA: f64 = 9.0;
const PHASES: usize = 256;
const OUT: u64 = RATE as u64;

pub struct Resampler {
    rate: u64,
    /// Input frames on each side of an output frame.
    half: usize,
    /// `PHASES + 1` rows of `2 * half` coefficients.
    table: Vec<f32>,
    history: Vec<Frame>,
    /// The next output's place in `history`, in input frames times [`RATE`].
    position: u64,
}

fn bessel(x: f64) -> f64 {
    let (mut sum, mut term) = (1.0, 1.0);
    for k in 1..50 {
        term *= (x / (2.0 * f64::from(k))).powi(2);
        sum += term;
        if term < sum * 1e-12 {
            break;
        }
    }
    sum
}

impl Resampler {
    /// Converts from `rate` frames a second.
    pub fn new(rate: u32) -> Self {
        let cutoff = (f64::from(RATE) / f64::from(rate)).min(1.0) * CUTOFF;
        let half = (ZEROS / cutoff).ceil() as usize;
        let mut table = Vec::with_capacity((PHASES + 1) * 2 * half);
        for phase in 0..=PHASES {
            let fraction = phase as f64 / PHASES as f64;
            let row: Vec<f64> = (0..2 * half)
                .map(|i| {
                    let t = i as f64 - (half - 1) as f64 - fraction;
                    let edge = 1.0 - (t / half as f64).powi(2);
                    let window = bessel(BETA * edge.max(0.0).sqrt()) / bessel(BETA);
                    let x = PI * cutoff * t;
                    let sinc = if x.abs() < 1e-9 { 1.0 } else { x.sin() / x };
                    sinc * window
                })
                .collect();
            let sum: f64 = row.iter().sum();
            table.extend(row.iter().map(|c| (c / sum) as f32));
        }
        let mut this = Self {
            rate: u64::from(rate),
            half,
            table,
            history: Vec::new(),
            position: 0,
        };
        this.reset();
        this
    }

    /// Forgets what came before, after a break in the input.
    pub fn reset(&mut self) {
        self.history.clear();
        self.history.resize(self.half - 1, [0.0, 0.0]);
        self.position = (self.half - 1) as u64 * OUT;
    }

    /// Appends the output that `input` completes. Returns the time of the first appended frame
    /// relative to the first frame of `input`, in seconds: zero or negative, because the filter
    /// waits for the frames that follow.
    pub fn process(&mut self, input: &[Frame], out: &mut Vec<Frame>) -> f64 {
        let first = self.position as f64 / OUT as f64 - self.history.len() as f64;
        self.history.extend_from_slice(input);
        let taps = 2 * self.half;
        loop {
            let index = (self.position / OUT) as usize;
            if index + self.half >= self.history.len() {
                break;
            }
            let phase = (self.position % OUT) as f64 / OUT as f64 * PHASES as f64;
            let row = (phase as usize).min(PHASES - 1);
            let blend = (phase - row as f64) as f32;
            let start = index + 1 - self.half;
            let low = &self.table[row * taps..(row + 1) * taps];
            let high = &self.table[(row + 1) * taps..(row + 2) * taps];
            let mut frame = [0.0f32, 0.0];
            for ((sample, a), b) in self.history[start..start + taps].iter().zip(low).zip(high) {
                let c = a + (b - a) * blend;
                frame[0] += sample[0] * c;
                frame[1] += sample[1] * c;
            }
            out.push(frame);
            self.position += self.rate;
        }
        let done = ((self.position / OUT) as usize + 1).saturating_sub(self.half);
        let done = done.min(self.history.len());
        self.history.drain(..done);
        self.position -= done as u64 * OUT;
        first / self.rate as f64
    }
}
