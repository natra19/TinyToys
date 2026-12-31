//! The recorder with a generated screen and a GIF at the end.

use super::*;
use crate::record::video::tests::pipeline::{plan, settings};

/// Records the generated screen until `stop` is done with the recorder.
fn record(limits: Limits, busy: Duration, stop: impl FnOnce(&Recorder)) -> (GifOutcome, Folders) {
    let folders = Folders(tempfile::tempdir().unwrap());
    let (ended, outcome) = mpsc::channel();
    let recorder = Recorder::launch_gif(
        settings(folders.0.path(), limits),
        &folders.0.path().join("temp"),
        plan(),
        move |sizes| {
            let plain = crate::record::video::convert::Plain::bgra(sizes.crop);
            Ok((Screen::new((400, 240), busy), plain, false))
        },
        move |result| ended.send(result).unwrap(),
    )
    .unwrap();
    stop(&recorder);
    let outcome = outcome.recv_timeout(Duration::from_secs(20)).unwrap();
    drop(recorder);
    (outcome, folders)
}

struct Folders(tempfile::TempDir);

impl Folders {
    fn temp(&self) -> Vec<String> {
        files(&self.0.path().join("temp"))
    }
}

#[test]
fn a_limit_ends_the_recording_and_the_gif_replays_it() {
    let _limit = time_limit(60);
    let limits = Limits {
        duration: Some(ms(1500)),
        bytes: None,
    };
    let (outcome, folders) = record(limits, ms(1000), |_| {});
    assert_eq!(outcome.reason, StopReason::TimeLimit);
    let [name] = &folders.temp()[..] else {
        panic!("{:?}", folders.temp());
    };
    assert!(is_temp_file(name), "{name}");
    let gif = Decoded::read(&encode(outcome.frames.unwrap(), folders.0.path()));
    assert!(folders.temp().is_empty());
    assert_eq!(gif.size, (320, 192));
    // red, then blue, then still
    let last = gif.frames.len() - 1;
    let rgb = |[b, g, r]: [u8; 3]| [r, g, b];
    assert_eq!(gif.pixel(0, 100, 100), rgb(RED));
    assert_eq!(gif.pixel(last, 100, 100), rgb(BLUE));
    let total: u32 = gif.delays().iter().map(|&d| u32::from(d)).sum();
    assert!((140..=200).contains(&total), "{total}");
}

#[test]
fn a_pause_is_left_out() {
    let _limit = time_limit(60);
    let (outcome, folders) = record(Limits::default(), ms(5000), |recorder| {
        let controller = recorder.controller();
        std::thread::sleep(ms(500));
        controller.pause();
        std::thread::sleep(ms(1200));
        controller.resume();
        std::thread::sleep(ms(500));
        controller.stop(StopReason::User);
    });
    let gif = Decoded::read(&encode(outcome.frames.unwrap(), folders.0.path()));
    let total: u32 = gif.delays().iter().map(|&d| u32::from(d)).sum();
    assert!((80..=190).contains(&total), "{total}");
    assert!(outcome.duration < ms(2000), "{:?}", outcome.duration);
}

#[test]
fn a_discarded_recording_leaves_nothing() {
    let _limit = time_limit(60);
    let (outcome, folders) = record(Limits::default(), ms(5000), |recorder| {
        std::thread::sleep(ms(300));
        recorder.controller().stop(StopReason::Discard);
    });
    assert!(outcome.frames.is_none());
    assert!(folders.temp().is_empty());
}
