//! A hardware encoder slower than the frame rate, over minutes of media time.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use tt_core::capture::record::grid::Grid;

use super::read::read;
use super::writer::{FORMAT, nv12};
use crate::record::video::mf::Runtime;
use crate::record::video::muxer::{Muxer, Picture, Sink};
use crate::record::video::writer::Mp4Writer;

/// Samples a fragment of the fake file holds.
const FRAGMENT: usize = 30;

#[derive(Default)]
struct Model {
    /// Lengths in slots as handed over.
    lengths: Vec<u32>,
    /// Media time of the capture, and samples the encoder has done by then.
    now: f64,
    encoded: f64,
    /// Slots the fake file holds.
    file: u64,
    reported: usize,
    most_behind: f64,
}

impl Model {
    /// Time passes: the encoder works on.
    fn until(&mut self, now: Duration, speed: f64) {
        let done = self.encoded + (now.as_secs_f64() - self.now).max(0.0) * speed;
        self.encoded = done.min(self.lengths.len() as f64);
        self.now = now.as_secs_f64();
    }
}

/// What [`Mp4Writer`] does with a hardware encoder, with an encoder of `speed` samples a second
/// and a file sink that keeps one slot of the last sample of each fragment.
struct SlowEncoder {
    grid: Grid,
    model: Rc<RefCell<Model>>,
}

impl Sink for SlowEncoder {
    fn picture(
        &mut self,
        _: &[u8],
        time: Duration,
        duration: Duration,
        _: bool,
    ) -> windows::core::Result<()> {
        let mut m = self.model.borrow_mut();
        // the file lags one fragment behind what was written
        while m.lengths.len() >= m.reported + 2 * FRAGMENT {
            let run = &m.lengths[m.reported..m.reported + FRAGMENT];
            let slots: u32 = run[..FRAGMENT - 1].iter().sum::<u32>() + 1;
            self.grid.stored(FRAGMENT, u64::from(slots));
            m.file += u64::from(slots);
            m.reported += FRAGMENT;
        }
        let behind = m.lengths.len() as f64 - m.encoded;
        self.grid.adapt(behind as u64, 30);
        for (_, length) in self.grid.fill(time + duration) {
            m.lengths.push(length);
        }
        m.most_behind = m.most_behind.max(m.lengths.len() as f64 - m.encoded);
        Ok(())
    }

    fn sound(&mut self, _: &[i16], _: Duration) -> windows::core::Result<()> {
        Ok(())
    }

    fn backlog(&self) -> u64 {
        let m = self.model.borrow();
        (m.lengths.len() as f64 - m.encoded) as u64
    }

    fn finish(&mut self) -> windows::core::Result<()> {
        Ok(())
    }
}

#[test]
fn a_slow_encoder_gets_fewer_pictures_evenly_and_the_time_stays() {
    for speed in [12.0, 25.0] {
        let model = Rc::new(RefCell::new(Model::default()));
        let mut muxer = Muxer::new(Box::new(SlowEncoder {
            grid: Grid::new(30),
            model: Rc::clone(&model),
        }));
        let picture = Arc::new(vec![0; 1920 * 1080 * 3 / 2]);
        // five minutes, a changing screen for the first half and then pictures twice a second
        let mut time = Duration::ZERO;
        while time < Duration::from_secs(300) {
            model.borrow_mut().until(time, speed);
            muxer
                .picture(Picture {
                    nv12: Arc::clone(&picture),
                    time,
                })
                .unwrap();
            let busy = time < Duration::from_secs(150);
            time += Duration::from_millis(if busy { 33 } else { 500 });
        }
        muxer.finish(time, Duration::from_millis(33)).unwrap();
        let m = model.borrow();
        let tail: u64 = m.lengths[m.reported..].iter().map(|&l| u64::from(l)).sum();
        let seconds = (m.file + tail) as f64 / 30.0;
        assert!(
            (seconds - time.as_secs_f64()).abs() < 1.0,
            "{speed}: {seconds}"
        );
        let longest = m.lengths.iter().max().copied().unwrap_or(0);
        println!(
            "slow encoder {speed}/s: {seconds:.2} s, longest {longest} slots, most behind {:.0}, \
             {} pictures written, {} left out",
            m.most_behind, muxer.written, muxer.dropped
        );
        assert!(longest <= 6, "{speed}: a sample of {longest} slots");
        assert!(m.most_behind < 150.0, "{speed}: {} behind", m.most_behind);
        // the second half is not starved: what was drawn keeps coming
        let samples = m.lengths.len() as f64;
        assert!(samples > speed * 300.0 * 0.6, "{speed}: {samples} samples");
        assert!(muxer.dropped < 500, "{speed}: {} dropped", muxer.dropped);
    }
}

/// The real file sink: what it loses of long samples is read back from the file and repaid.
#[test]
fn a_real_file_keeps_the_time_when_samples_are_left_out() {
    let _limit = super::time_limit(40);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("a.mp4");
    let step = Duration::from_millis(100);
    {
        let _runtime = Runtime::start().unwrap();
        let mut writer = Mp4Writer::create(&path, &FORMAT).unwrap();
        writer.constant_rate(&path);
        writer.pretend_backlog = Some(1000);
        for i in 0..120u32 {
            let picture = nv12(FORMAT.width, FORMAT.height, (60 + i as u8, 128, 128));
            writer.picture(&picture, step * i, step, false).unwrap();
            // the sink writes its fragments on threads of its own
            std::thread::sleep(Duration::from_millis(5));
        }
        writer.finish().unwrap();
    }
    let video = read(&path);
    assert!(video.times.len() < 200, "{} samples", video.times.len());
    assert!(
        video.end.abs_diff(step * 120) <= Duration::from_millis(1100),
        "{:?} with {} samples",
        video.end,
        video.times.len()
    );
}
