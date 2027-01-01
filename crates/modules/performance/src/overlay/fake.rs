//! A window and a sampler source that record, and samples to feed the overlay.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::Instant;

use tt_core::perf::{
    CpuSample, CpuTemperature, DeviceData, DeviceId, DeviceSample, GpuSample, MemorySample,
    PerfSample, Unavailable,
};
use tt_win::window_style::{Point, Rect};

use super::{Content, Foreground, OverlayError, OverlayWindow, Screen};
use crate::sampler::{MakeSource, Source};

#[derive(Debug, Default)]
pub(crate) struct Log {
    pub(crate) shown: Vec<Content>,
    pub(crate) placed: Vec<Point>,
    pub(crate) opacity: Vec<u8>,
    pub(crate) hidden: usize,
    pub(crate) dropped: usize,
    pub(crate) front: Foreground,
    pub(crate) fails: bool,
    pub(crate) two_screens: bool,
}

pub(crate) struct Window(pub(crate) Rc<RefCell<Log>>);

impl OverlayWindow for Window {
    fn foreground(&mut self) -> Foreground {
        self.0.borrow().front.clone()
    }

    fn screens(&mut self) -> Vec<Screen> {
        let screen = |path: &str, x, primary| Screen {
            path: path.to_owned(),
            bounds: Rect {
                x,
                y: 0,
                width: 1920,
                height: 1080,
            },
            primary,
            dpi: 96,
        };
        let mut screens = vec![screen("one", 0, true)];
        if self.0.borrow().two_screens {
            screens.push(screen("two", 1920, false));
        }
        screens
    }

    fn show(&mut self, content: &Content) -> Result<(i32, i32), OverlayError> {
        let mut log = self.0.borrow_mut();
        if log.fails {
            return Err(OverlayError("made to fail".to_owned()));
        }
        log.shown.push(content.clone());
        Ok((200, 30))
    }

    fn place(&mut self, at: Point) -> Result<(), OverlayError> {
        self.0.borrow_mut().placed.push(at);
        Ok(())
    }

    fn set_opacity(&mut self, percent: u8) -> Result<(), OverlayError> {
        self.0.borrow_mut().opacity.push(percent);
        Ok(())
    }

    fn hide(&mut self) {
        self.0.borrow_mut().hidden += 1;
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        self.0.borrow_mut().dropped += 1;
    }
}

/// Records every demand it is sampled with.
struct Recording(mpsc::Sender<tt_core::perf::Demand>);

impl Source for Recording {
    fn sample(&mut self, demand: &tt_core::perf::Demand) -> PerfSample {
        let _ = self.0.send(*demand);
        sample(Vec::new())
    }

    fn release(&mut self, _: &tt_core::perf::Demand) {}

    fn retry(&mut self) {}
}

pub(crate) fn source() -> (MakeSource, Receiver<tt_core::perf::Demand>) {
    let (sent, received) = mpsc::channel();
    let sent = std::sync::Mutex::new(sent);
    let make: MakeSource = Arc::new(move || {
        let sent = sent.lock().map(|sent| sent.clone());
        Box::new(Recording(
            sent.expect("invariant: nothing panics holding it"),
        ))
    });
    (make, received)
}

pub(crate) fn sample(devices: Vec<DeviceSample>) -> PerfSample {
    PerfSample {
        at: Instant::now(),
        processes: None,
        totals: None,
        devices,
        connections: None,
    }
}

fn device(id: DeviceId, data: DeviceData) -> DeviceSample {
    DeviceSample {
        id,
        name: String::new(),
        data,
    }
}

pub(crate) fn cpu_of(total: f32) -> CpuSample {
    let none = Unavailable::NotReported;
    CpuSample {
        model: Err(none),
        total: Ok(total),
        per_core: Err(none),
        clock_mhz: Err(none),
        power_watts: Err(none),
        temperature: Ok(CpuTemperature::Asus(58.0)),
        fans: None,
        processes: Err(none),
        threads: Err(none),
        uptime: Err(none),
    }
}

pub(crate) fn cpu(sample: CpuSample) -> DeviceSample {
    device(DeviceId::Cpu, DeviceData::Cpu(sample))
}

pub(crate) fn memory(used: u64) -> DeviceSample {
    let none = Err(Unavailable::NotReported);
    let sample = MemorySample {
        used: Ok(used),
        total: none,
        available: none,
        committed: none,
        commit_limit: none,
        cached: none,
    };
    device(DeviceId::Memory, DeviceData::Memory(sample))
}

pub(crate) fn gpu_of(load: f32, celsius: f32) -> GpuSample {
    let none = Unavailable::NotReported;
    GpuSample {
        utilization: Ok(load),
        dedicated_used: Ok(1 << 30),
        dedicated_total: Err(none),
        temperature: Ok(celsius),
        power_watts: Err(none),
        clock_mhz: Err(none),
        fan_percent: Err(none),
    }
}

pub(crate) fn gpu(luid: u64, sample: GpuSample) -> DeviceSample {
    device(DeviceId::Gpu(luid), DeviceData::Gpu(sample))
}
