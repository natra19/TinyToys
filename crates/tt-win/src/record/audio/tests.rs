//! Generated sound and fake devices; no real device is opened, except by the ignored test.

use std::collections::VecDeque;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tt_core::capture::audio::{Format, Packet, SampleKind, Source};
use windows::Win32::Foundation::{E_ACCESSDENIED, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::core::w;

use super::devices::{Watch, problem};
use super::pump::{Board, Endpoint, Gone, Pump};
use super::signal::Signal;
use super::*;

mod recorded;

fn ms(value: u64) -> Duration {
    Duration::from_millis(value)
}

const SOUND: f32 = 0.5;

/// Delivers the packets put in, all of one level.
#[derive(Clone, Default)]
struct Fake(Arc<Mutex<FakeState>>);

#[derive(Default)]
struct FakeState {
    /// Capture time and frames.
    waiting: VecDeque<(Duration, usize)>,
    gone: bool,
    closed: bool,
}

struct Open(Fake);

impl Fake {
    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.0.lock().unwrap()
    }

    fn put(&self, at: Duration, frames: usize) {
        self.state().waiting.push_back((at, frames));
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.state().closed = true;
    }
}

impl Endpoint for Open {
    fn format(&self) -> Format {
        Format::new(SampleKind::F32, 1, 48_000, 0).unwrap()
    }

    fn event(&self) -> Option<HANDLE> {
        None
    }

    fn read(&mut self, take: &mut dyn FnMut(Packet<'_>)) -> Result<(), Gone> {
        let mut state = self.0.state();
        if state.gone {
            return Err(Gone);
        }
        while let Some((at, frames)) = state.waiting.pop_front() {
            let data = SOUND.to_le_bytes().repeat(frames);
            take(Packet {
                time: Some(at),
                broken: false,
                frames,
                data: Some(&data),
            });
        }
        Ok(())
    }
}

/// The left channel as it arrives, with the time of the first block.
#[derive(Clone, Default)]
struct Heard(Arc<Mutex<(Option<Duration>, Vec<i16>)>>);

impl Heard {
    fn output(&self) -> pump::Output {
        let heard = Arc::clone(&self.0);
        Box::new(move |at, samples| {
            let mut heard = heard.lock().unwrap();
            let start = *heard.0.get_or_insert(at);
            let expected = start + Duration::from_nanos(heard.1.len() as u64 * 62_500 / 3);
            assert!(at.abs_diff(expected) < ms(1), "a gap: {at:?} {expected:?}");
            heard.1.extend(samples.iter().step_by(2));
        })
    }

    /// Start, length in milliseconds and the sample `at` milliseconds after `from`.
    fn start(&self) -> Duration {
        self.0.lock().unwrap().0.unwrap()
    }

    fn length(&self) -> Duration {
        ms(self.0.lock().unwrap().1.len() as u64 / 48)
    }

    fn at(&self, time: Duration) -> i16 {
        let start = self.start();
        let index = (time - start).as_nanos() * 48 / 1_000_000;
        self.0.lock().unwrap().1[index as usize]
    }
}

const BOTH: Sources = Sources {
    system: true,
    microphone: true,
};

#[test]
fn everything_from_the_start_is_kept_until_the_recorder_is_there() {
    let board = Board::default();
    let mut pump = Pump::new(ms(5_000), BOTH, &board);
    let device = Fake::default();
    pump.add(Source::System, Box::new(Open(device.clone())));
    device.put(ms(5_100), 4_800);
    for turn in 0..40 {
        pump.turn(ms(5_000 + turn * 100));
    }
    let heard = Heard::default();
    pump.begin(heard.output());
    pump.turn(ms(9_000));
    // from a second before the start to 200 ms ago
    assert_eq!(heard.start(), ms(4_000));
    assert_eq!(heard.length(), ms(4_800));
    assert_eq!(heard.at(ms(5_050)), 0);
    assert_eq!(heard.at(ms(5_150)), 16_384);
    pump.finish(ms(9_300));
    assert_eq!(heard.length(), ms(5_300));
    assert!(device.state().closed);
}

#[test]
fn a_lost_device_is_closed_at_once_and_the_other_goes_on() {
    let board = Board::default();
    let mut pump = Pump::new(ms(5_000), BOTH, &board);
    let (system, microphone) = (Fake::default(), Fake::default());
    pump.add(Source::System, Box::new(Open(system.clone())));
    pump.add(Source::Microphone, Box::new(Open(microphone.clone())));
    let heard = Heard::default();
    pump.begin(heard.output());
    assert_eq!(pump.changed(), None);
    system.put(ms(5_000), 4_800);
    microphone.put(ms(5_000), 4_800);
    pump.turn(ms(5_100));
    microphone.state().gone = true;
    pump.turn(ms(5_110));
    let status = pump.changed().unwrap();
    assert_eq!(status.microphone, SourceState::Lost);
    assert_eq!(status.system, SourceState::Live);
    assert!(microphone.state().closed && !system.state().closed);
    assert_eq!(pump.changed(), None);
    system.put(ms(5_200), 4_800);
    pump.finish(ms(5_400));
    assert_eq!(heard.at(ms(5_050)), 31_986, "two sources, rounded off");
    assert_eq!(heard.at(ms(5_250)), 16_384);
    assert_eq!(heard.at(ms(5_350)), 0);
}

fn fake(device: &Fake) -> impl FnOnce(&Arc<Signal>) -> Result<Opened, SoundError> + use<> {
    let device = device.clone();
    move |_| {
        Ok(Opened {
            endpoints: vec![(Source::Microphone, Box::new(Open(device)))],
            lost: vec![Source::System],
            _keep: Box::new(()),
        })
    }
}

#[test]
fn the_thread_delivers_up_to_the_end_and_closes_the_devices() {
    let device = Fake::default();
    let (told, events) = mpsc::channel();
    let capture = SoundCapture::launch(BOTH, fake(&device), move |event| {
        let _ = told.send(event);
    })
    .unwrap();
    let status = capture.status();
    assert_eq!(status.system, SourceState::Lost);
    assert_eq!(status.microphone, SourceState::Live);
    let heard = Heard::default();
    let from = clock();
    capture.deliver(heard.output());
    std::thread::sleep(ms(500));
    // the source that was never there is told, then the device that goes away
    let next = || match events.recv_timeout(ms(5_000)).unwrap() {
        SoundEvent::Changed(status) => status,
        SoundEvent::Failed => panic!("the thread failed"),
    };
    assert_eq!(next().microphone, SourceState::Live);
    device.state().gone = true;
    assert_eq!(next().microphone, SourceState::Lost);
    let until = clock();
    capture.finish();
    assert!(device.state().closed);
    let end = heard.start() + heard.length();
    assert!(
        heard.start() < from && end + ms(2) >= until,
        "{end:?} {until:?}"
    );
}

#[test]
fn a_microphone_that_cannot_be_opened_is_an_error() {
    let error = SoundError::Microphone(MicrophoneProblem::Denied);
    let wanted = error.clone();
    let result = SoundCapture::launch(BOTH, move |_| Err(error), |_| {});
    assert_eq!(result.err(), Some(wanted));
    assert_eq!(problem(&E_ACCESSDENIED.into()), MicrophoneProblem::Denied);
}

#[test]
fn only_changes_of_the_recorded_devices_lose_a_source() {
    let signal = Arc::new(Signal::new().unwrap());
    let watch: IMMNotificationClient = Watch {
        signal: Arc::clone(&signal),
        ids: [Some("out".encode_utf16().collect()), None],
    }
    .into();
    let lost = || signal.take_lost().collect::<Vec<_>>();
    // SAFETY: our own implementation, with constant strings.
    unsafe {
        watch.OnDeviceRemoved(w!("other")).unwrap();
        watch
            .OnDeviceStateChanged(w!("out"), DEVICE_STATE_ACTIVE)
            .unwrap();
        watch
            .OnDefaultDeviceChanged(eRender, eConsole, w!("out"))
            .unwrap();
        watch
            .OnDefaultDeviceChanged(eRender, eCommunications, w!("new"))
            .unwrap();
        watch
            .OnDefaultDeviceChanged(eCapture, eConsole, w!("new"))
            .unwrap();
        assert_eq!(lost(), []);
        watch
            .OnDefaultDeviceChanged(eRender, eConsole, w!("new"))
            .unwrap();
        assert_eq!(lost(), [Source::System]);
        watch
            .OnDeviceStateChanged(w!("out"), DEVICE_STATE_UNPLUGGED)
            .unwrap();
        assert_eq!(lost(), [Source::System]);
    }
}

/// Desktop only: opens the real loopback and microphone for three seconds and prints counts.
/// Nothing is kept or written.
#[test]
#[ignore = "records the real system sound and microphone; run by hand"]
fn the_real_devices_deliver_a_continuous_stream() {
    println!("microphones: {}", microphones().unwrap().len());
    let capture = SoundCapture::open(BOTH, |event| println!("{event:?}")).unwrap();
    println!("{:?}", capture.status());
    let heard = Heard::default();
    capture.deliver(heard.output());
    std::thread::sleep(ms(3_000));
    capture.finish();
    let peak = heard
        .0
        .lock()
        .unwrap()
        .1
        .iter()
        .map(|s| s.unsigned_abs())
        .max();
    println!("{:?} of sound, peak {peak:?}", heard.length());
    assert!(heard.length() >= ms(4_000));
}
