use std::f64::consts::PI;
use std::time::Duration;

use super::resample::Resampler;
use super::{Format, Frame, Packet, RATE, SampleKind, SoundStream, Source};

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

fn float(rate: u32) -> Format {
    Format::new(SampleKind::F32, 2, rate, 3).unwrap()
}

fn bytes(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

/// A stereo packet of one value.
fn level(value: f32, frames: usize) -> Vec<u8> {
    bytes(&vec![value; frames * 2])
}

fn packet(data: &[u8], time: Duration) -> Packet<'_> {
    Packet {
        time: Some(time),
        broken: false,
        frames: data.len() / 8,
        data: Some(data),
    }
}

/// Collects the left channel and checks that the stream has no gap.
#[derive(Default)]
struct Out {
    left: Vec<i16>,
}

impl Out {
    fn drain(&mut self, stream: &mut SoundStream, until: Duration) {
        stream.drain(until, |time, block| {
            let expected =
                Duration::from_nanos(self.left.len() as u64 * 1_000_000_000 / u64::from(RATE));
            assert_eq!(time, ms(1000) + expected);
            self.left.extend(block.iter().step_by(2));
        });
    }

    /// The sample at `at` after the start.
    fn at(&self, at: u64) -> i16 {
        self.left[(at * 48) as usize]
    }
}

fn started() -> SoundStream {
    let mut stream = SoundStream::new(ms(1000));
    stream.connect(Source::System, float(RATE));
    stream
}

#[test]
fn every_sample_kind_and_channel_count_becomes_stereo() {
    let half: [(SampleKind, Vec<u8>); 6] = [
        (SampleKind::U8, vec![192]),
        (SampleKind::I16, 16_384i16.to_le_bytes().to_vec()),
        (SampleKind::I24, vec![0, 0, 0x40]),
        (SampleKind::I32, 0x4000_0000i32.to_le_bytes().to_vec()),
        (SampleKind::F32, 0.5f32.to_le_bytes().to_vec()),
        (SampleKind::F64, 0.5f64.to_le_bytes().to_vec()),
    ];
    for (kind, sample) in half {
        let mono = Format::new(kind, 1, 44_100, 0).unwrap();
        assert_eq!(mono.decode(&sample.repeat(2)), [[0.5, 0.5]; 2], "{kind:?}");
    }
    // 5.1: front left, front right, centre, low frequency, back left, back right.
    let surround = Format::new(SampleKind::F32, 6, RATE, 0x3F).unwrap();
    let frame = surround.decode(&bytes(&[0.1, 0.2, 0.4, 0.9, 0.2, 0.0]))[0];
    let fold = std::f32::consts::FRAC_1_SQRT_2;
    assert!((frame[0] - (0.1 + 0.6 * fold)).abs() < 1e-6, "{frame:?}");
    assert!((frame[1] - (0.2 + 0.4 * fold)).abs() < 1e-6, "{frame:?}");
    assert_eq!(surround.decode(&bytes(&[f32::NAN; 6])), [[0.0, 0.0]]);
    assert!(Format::new(SampleKind::I16, 0, RATE, 0).is_none());
}

fn sine(frequency: f64, rate: u32, at: f64) -> f32 {
    (0.5 * (2.0 * PI * frequency * at / f64::from(rate)).sin()) as f32
}

/// One second of a sine in 10 ms packets, converted.
fn resampled(frequency: f64, rate: u32) -> Vec<Frame> {
    let mut resampler = Resampler::new(rate);
    let mut out = Vec::new();
    let step = rate as usize / 100;
    for block in 0..100 {
        let input: Vec<Frame> = (0..step)
            .map(|i| [sine(frequency, rate, (block * step + i) as f64); 2])
            .collect();
        let before = out.len() as f64 / f64::from(RATE);
        let offset = resampler.process(&input, &mut out);
        // the reported offset places the first new frame where it is
        let first = (block * step) as f64 / f64::from(rate) + offset;
        assert!(
            (first - before).abs() < 1.5 / f64::from(RATE),
            "{first} {before}"
        );
    }
    out
}

#[test]
fn resampled_tones_keep_their_pitch_and_level() {
    for rate in [8_000, 16_000, 22_050, 44_100, 96_000, 192_000] {
        let frequency = if rate < 16_000 { 1_000.0 } else { 5_000.0 };
        let out = resampled(frequency, rate);
        assert!(
            (out.len() as i64 - 48_000).abs() < 300,
            "{rate} {}",
            out.len()
        );
        for (i, frame) in out.iter().enumerate().skip(1_000) {
            let wanted = sine(frequency, RATE, i as f64);
            assert!(
                (frame[0] - wanted).abs() < 0.001,
                "{rate} {i} {frame:?} {wanted}"
            );
        }
    }
}

#[test]
fn tones_above_the_new_limit_do_not_fold_back() {
    for (frequency, rate) in [(30_000.0, 96_000), (26_000.0, 96_000), (60_000.0, 192_000)] {
        let out = resampled(frequency, rate);
        let peak = out[1_000..].iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
        // -60 dB under the input's 0.5
        assert!(peak < 0.0005, "{frequency} {rate}: {peak}");
    }
}

#[test]
fn silence_fills_the_start_and_the_gaps_and_late_data_is_cut() {
    let mut stream = started();
    let mut out = Out::default();
    // nothing for 100 ms, then 50 ms of sound
    let sound = level(0.5, 2_400);
    stream.packet(Source::System, packet(&sound, ms(1100)), ms(1150));
    out.drain(&mut stream, ms(1400));
    assert_eq!(out.left.len(), 400 * 48);
    assert_eq!(
        [out.at(99), out.at(101), out.at(149), out.at(151)],
        [0, 16_384, 16_384, 0]
    );
    // 30 ms of this one are already handed out as silence
    stream.packet(Source::System, packet(&sound, ms(1370)), ms(1440));
    // no time: appended
    let mut untimed = packet(&sound, ms(0));
    untimed.time = None;
    stream.packet(Source::System, untimed, ms(1440));
    // a time far in the future is not believed either
    stream.packet(Source::System, packet(&sound, ms(9000)), ms(1440));
    out.drain(&mut stream, ms(1600));
    assert_eq!([out.at(401), out.at(519), out.at(521)], [16_384, 16_384, 0]);
}

#[test]
fn a_source_that_vanishes_and_comes_back_leaves_silence_between() {
    let mut stream = started();
    let mut out = Out::default();
    let sound = level(0.5, 480);
    stream.packet(Source::System, packet(&sound, ms(1000)), ms(1010));
    out.drain(&mut stream, ms(1500));
    stream.connect(
        Source::System,
        Format::new(SampleKind::I16, 1, RATE, 0).unwrap(),
    );
    let mono: Vec<u8> = 8_192i16.to_le_bytes().repeat(480);
    let mut back = packet(&mono, ms(1600));
    back.frames = 480;
    stream.packet(Source::System, back, ms(1610));
    out.drain(&mut stream, ms(1700));
    assert_eq!(
        [out.at(5), out.at(300), out.at(599), out.at(605)],
        [16_384, 0, 0, 8_192]
    );
    // a source connected late starts at the present
    stream.connect(Source::Microphone, float(RATE));
    let quiet = level(0.25, 480);
    stream.packet(Source::Microphone, packet(&quiet, ms(1700)), ms(1710));
    out.drain(&mut stream, ms(1710));
    assert_eq!(out.at(705), 8_192);
}

#[test]
fn two_sources_add_up_and_loud_sums_are_rounded_off() {
    let mut stream = started();
    stream.connect(Source::Microphone, float(RATE));
    let mut out = Out::default();
    for (i, value) in [0.25, 0.45, 0.6, 1.0, 4.0].into_iter().enumerate() {
        let data = level(value, 480);
        let time = ms(1000 + i as u64 * 10);
        stream.packet(Source::System, packet(&data, time), time + ms(10));
        stream.packet(Source::Microphone, packet(&data, time), time + ms(10));
    }
    out.drain(&mut stream, ms(1050));
    let mixed: Vec<i16> = [5, 15, 25, 35, 45].map(|t| out.at(t)).to_vec();
    assert_eq!(mixed[..2], [16_384, 29_490]);
    assert!(mixed[2] > 32_000 && mixed[2] < 32_767, "{mixed:?}");
    assert!(mixed[2] <= mixed[3] && mixed[3] <= mixed[4], "{mixed:?}");
}

/// SR-02: ten minutes of a device whose clock runs fast or slow, with jitter.
#[test]
fn drift_is_corrected_and_stays_far_under_100_ms() {
    for parts_per_million in [-1_000i64, -100, 100, 1_000] {
        let mut stream = started();
        let frames = 480;
        let sound = level(0.5, frames);
        let silence = level(0.0, frames);
        let mut drained = 0u64;
        let mut marks = Vec::new();
        for n in 0..60_000u64 {
            // the device takes this long for 10 ms of its samples
            let real = n as i64 * (10_000_000 - parts_per_million * 10);
            let jitter = [0, 300_000, -200_000, 100_000][(n % 4) as usize];
            let time = ms(1000) + Duration::from_nanos((real + jitter).max(0) as u64);
            // a mark of 10 ms every minute
            let data = if n % 6_000 == 5_000 { &sound } else { &silence };
            if n % 6_000 == 5_000 {
                marks.push(real / 1_000_000);
            }
            stream.packet(Source::System, packet(data, time), time + ms(10));
            stream.drain(time.saturating_sub(ms(200)), |_, block| {
                for (i, &sample) in block.iter().step_by(2).enumerate() {
                    let at = (drained + i as u64) / 48;
                    if sample > 8_000 && marks.first().is_some_and(|&m| at as i64 > m - 100) {
                        let mark = marks.remove(0);
                        assert!(
                            (at as i64 - mark).abs() <= 5,
                            "{parts_per_million}: {at} {mark}"
                        );
                    }
                }
                drained += block.len() as u64 / 2;
            });
        }
        assert!(marks.len() <= 1, "{parts_per_million}: {marks:?}");
    }
}
