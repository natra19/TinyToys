//! The metrics of this stage, in their fixed order, and what a sample says about each.

use tt_core::perf::fps::{FpsAccess, FpsReading};
use tt_core::perf::{
    CpuSample, CpuTemperature, DeviceData, GpuSample, PerfSample, Reading, Unavailable,
    busiest_adapter,
};
use tt_core::settings::Overlay;

use crate::format;
use crate::fps::{FpsSnapshot, Problem};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Metric {
    Fps,
    FrameTime,
    Low1,
    Cpu,
    Gpu,
    CpuTemp,
    GpuTemp,
    CpuPower,
    GpuPower,
    Ram,
    Vram,
    Net,
    Fan,
    Battery,
}

impl Metric {
    pub const ALL: [Self; 14] = [
        Self::Fps,
        Self::FrameTime,
        Self::Low1,
        Self::Cpu,
        Self::Gpu,
        Self::CpuTemp,
        Self::GpuTemp,
        Self::CpuPower,
        Self::GpuPower,
        Self::Ram,
        Self::Vram,
        Self::Net,
        Self::Fan,
        Self::Battery,
    ];

    /// As written in the settings.
    pub fn id(self) -> &'static str {
        match self {
            Self::Fps => "fps",
            Self::FrameTime => "frametime",
            Self::Low1 => "low1",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
            Self::CpuTemp => "cpu_temp",
            Self::GpuTemp => "gpu_temp",
            Self::CpuPower => "cpu_power",
            Self::GpuPower => "gpu_power",
            Self::Ram => "ram",
            Self::Vram => "vram",
            Self::Net => "net",
            Self::Fan => "fan",
            Self::Battery => "battery",
        }
    }

    /// The text before the value. The CPU temperature is `CPU` where a sensor reads it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fps => "FPS",
            Self::FrameTime => "Frame",
            Self::Low1 => "1% low",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::CpuTemp => "Zone",
            Self::GpuTemp => "GPU temp",
            Self::CpuPower => "CPU power",
            Self::GpuPower => "GPU power",
            Self::Ram => "RAM",
            Self::Vram => "VRAM",
            Self::Net => "Net",
            Self::Fan => "Fan",
            Self::Battery => "Bat",
        }
    }

    /// The widest value, for a field that keeps its width.
    pub fn widest(self) -> &'static str {
        match self {
            Self::Fps | Self::Low1 => "0000",
            Self::FrameTime => "000.0 ms",
            Self::Cpu | Self::Gpu | Self::Battery => "100%",
            Self::CpuTemp | Self::GpuTemp => "100°C",
            Self::CpuPower | Self::GpuPower => "000 W",
            Self::Ram | Self::Vram => "000.0 GB",
            Self::Net => "↓ 0000 Mbps ↑ 0000 Mbps",
            Self::Fan => "0000 rpm",
        }
    }
}

/// The chosen metrics in the fixed order. Other ids in the file are ignored.
pub fn chosen(settings: &Overlay) -> Vec<Metric> {
    Metric::ALL
        .into_iter()
        .filter(|metric| settings.metrics.iter().any(|id| id == metric.id()))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub label: &'static str,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Value(Value),
    /// Missing for now: shown as `n/a`.
    Missing(&'static str),
    /// This PC cannot give it: not drawn; the reason follows `Not available: `.
    Unavailable(&'static str),
}

const NO_GPU: &str = "this PC has no GPU counters";
const NO_CPU_TEMP: &str = "this PC has no thermal zone and no sensor";
const ZONES_OFF: &str = "firmware thermal zones are turned off";
const NO_GPU_TEMP: &str = "the GPU driver does not report temperature";
const NO_CPU_POWER: &str = "this PC has no power meter for the processor";
const NO_GPU_POWER: &str = "the GPU driver does not report power";
const NO_VRAM: &str = "this PC has no GPU memory counter";
const NO_ADAPTER: &str = "this PC has no network adapter";
const NO_FAN: &str = "nothing on this PC reports a fan";
const NO_BATTERY: &str = "this PC has no battery";

/// What `sample` says about `metric`. The sample must have been taken for it.
pub fn read(metric: Metric, sample: &PerfSample) -> State {
    let state = match metric {
        Metric::Cpu => cpu(sample).map(|c| value(metric, c.total, format_percent)),
        Metric::CpuTemp => cpu(sample).map(cpu_temperature),
        Metric::CpuPower => cpu(sample).map(|c| match c.power_watts {
            Err(Unavailable::NoPowerMeter) => State::Unavailable(NO_CPU_POWER),
            watts => value(metric, watts, format_watts),
        }),
        Metric::Ram => memory_used(sample).map(|used| value(metric, used, format::bytes)),
        Metric::Gpu => Some(gpu_load(sample)),
        Metric::GpuTemp => Some(gpu_temperature(sample)),
        Metric::GpuPower => Some(gpu_power(sample)),
        Metric::Vram => Some(vram(sample)),
        Metric::Net => Some(network(sample)),
        Metric::Fan => Some(fan(sample)),
        Metric::Battery => Some(battery(sample)),
        // from the frame capture, not from a sample: see `read_fps`
        Metric::Fps | Metric::FrameTime | Metric::Low1 => None,
    };
    state.unwrap_or(State::Missing(metric.label()))
}

impl Metric {
    /// Comes from the frame capture.
    pub(crate) fn is_fps(self) -> bool {
        matches!(self, Self::Fps | Self::FrameTime | Self::Low1)
    }
}

/// What the capture says about one of the FPS metrics.
pub(crate) fn read_fps(metric: Metric, reading: FpsReading) -> State {
    let text = match metric {
        Metric::Fps => reading.fps.map(|fps| format!("{fps:.0}")),
        Metric::FrameTime => reading.frame_ms.map(|ms| format!("{ms:.1} ms")),
        Metric::Low1 => reading.low1.map(|fps| format!("{fps:.0}")),
        _ => None,
    };
    text.map_or(State::Missing(metric.label()), |text| {
        State::Value(Value {
            label: metric.label(),
            text,
        })
    })
}

/// What the overlay needs to know about the FPS access.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Access {
    /// `None` before Windows was read.
    pub(crate) state: Option<FpsAccess>,
    /// Frames can be captured, whatever the state says.
    pub(crate) usable: bool,
    pub(crate) unread: bool,
}

impl From<FpsSnapshot> for Access {
    fn from(snapshot: FpsSnapshot) -> Self {
        Self {
            state: snapshot.access,
            usable: snapshot.usable,
            unread: snapshot.problem == Some(Problem::Unread),
        }
    }
}

/// Why the FPS metrics are not drawn at all. `None` also before Windows was read: then they
/// are only missing for now.
pub(crate) fn fps_unavailable(access: Access) -> Option<&'static str> {
    if access.usable {
        return None;
    }
    if access.unread {
        return Some("your access to FPS could not be read");
    }
    match access.state? {
        FpsAccess::Active | FpsAccess::AlreadyHad => None,
        FpsAccess::SignOutNeeded => Some("FPS starts after you next sign in to Windows"),
        FpsAccess::Unsupported if tt_win::package::has_identity() => {
            Some("this version of TinyToys cannot turn FPS on")
        }
        FpsAccess::Unsupported => Some("this type of Windows account cannot use FPS"),
        FpsAccess::Blocked => Some("FPS is blocked on this PC"),
        FpsAccess::Off
        | FpsAccess::Waiting
        | FpsAccess::Refused
        | FpsAccess::Removing
        | FpsAccess::RemovedUntilSignOut => Some("FPS is off"),
    }
}

fn value<T>(metric: Metric, read: Reading<T>, text: impl FnOnce(T) -> String) -> State {
    match read {
        Ok(read) => State::Value(Value {
            label: metric.label(),
            text: text(read),
        }),
        Err(_) => State::Missing(metric.label()),
    }
}

fn format_percent(percent: f32) -> String {
    format!("{percent:.0}%")
}

fn format_celsius(celsius: f32) -> String {
    format!("{celsius:.0}°C")
}

fn format_watts(watts: f32) -> String {
    format!("{watts:.0} W")
}

fn cpu(sample: &PerfSample) -> Option<&CpuSample> {
    sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Cpu(cpu) => Some(cpu),
        _ => None,
    })
}

fn memory_used(sample: &PerfSample) -> Option<Reading<u64>> {
    sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Memory(memory) => Some(memory.used),
        _ => None,
    })
}

fn cpu_temperature(cpu: &CpuSample) -> State {
    // only a PC with the ASUS driver has fans here, and its sensor is the processor's
    let label = if cpu.fans.is_some() { "CPU" } else { "Zone" };
    let read = match &cpu.temperature {
        Ok(CpuTemperature::Asus(celsius)) => Some(("CPU", *celsius)),
        Ok(CpuTemperature::ThermalZones(zones)) => zones
            .iter()
            .map(|zone| zone.celsius)
            .reduce(f32::max)
            .map(|hottest| ("Zone", hottest)),
        Err(Unavailable::NotReported) => return State::Unavailable(NO_CPU_TEMP),
        Err(Unavailable::ThermalZonesOff) => return State::Unavailable(ZONES_OFF),
        Err(_) => None,
    };
    read.map_or(State::Missing(label), |(label, celsius)| {
        State::Value(Value {
            label,
            text: format_celsius(celsius),
        })
    })
}

fn gpus(sample: &PerfSample) -> impl Iterator<Item = &GpuSample> {
    sample
        .devices
        .iter()
        .filter_map(|device| match &device.data {
            DeviceData::Gpu(gpu) => Some(gpu),
            _ => None,
        })
}

/// "GPU" is [`busiest_adapter`], as `tt-win` picks the one whose driver it asks. Without any
/// load value it is the first adapter that is awake, else the first, for its reasons.
fn busiest(sample: &PerfSample) -> Option<&GpuSample> {
    busiest_adapter(gpus(sample).map(|gpu| (gpu, gpu.utilization.ok())))
        .or_else(|| gpus(sample).find(|gpu| gpu.utilization != Err(Unavailable::Asleep)))
        .or_else(|| gpus(sample).next())
}

fn gpu_load(sample: &PerfSample) -> State {
    let none = gpus(sample).all(|gpu| gpu.utilization == Err(Unavailable::NotReported));
    match busiest(sample) {
        Some(gpu) if !none => value(Metric::Gpu, gpu.utilization, format_percent),
        _ => State::Unavailable(NO_GPU),
    }
}

/// Whether the driver answered, so that what it left out is not there at all.
fn driver_answered(gpu: &GpuSample) -> bool {
    matches!(gpu.temperature, Ok(_) | Err(Unavailable::NoGpuTemperature))
}

fn gpu_temperature(sample: &PerfSample) -> State {
    match busiest(sample) {
        None => State::Unavailable(NO_GPU),
        Some(gpu) if gpu.temperature == Err(Unavailable::NoGpuTemperature) => {
            State::Unavailable(NO_GPU_TEMP)
        }
        Some(gpu) => value(Metric::GpuTemp, gpu.temperature, format_celsius),
    }
}

fn gpu_power(sample: &PerfSample) -> State {
    match busiest(sample) {
        None => State::Unavailable(NO_GPU),
        Some(gpu) if gpu.power_watts == Err(Unavailable::NotReported) && driver_answered(gpu) => {
            State::Unavailable(NO_GPU_POWER)
        }
        Some(gpu) => value(Metric::GpuPower, gpu.power_watts, format_watts),
    }
}

fn vram(sample: &PerfSample) -> State {
    match busiest(sample) {
        None => State::Unavailable(NO_GPU),
        Some(gpu) if gpu.dedicated_used == Err(Unavailable::NotReported) => {
            State::Unavailable(NO_VRAM)
        }
        Some(gpu) => value(Metric::Vram, gpu.dedicated_used, format::bytes),
    }
}

/// All listed adapters together.
fn network(sample: &PerfSample) -> State {
    let adapters: Vec<_> = sample
        .devices
        .iter()
        .filter_map(|device| match &device.data {
            DeviceData::Network(network) => Some(network),
            _ => None,
        })
        .collect();
    if adapters.is_empty() {
        return State::Unavailable(NO_ADAPTER);
    }
    let sum = |rates: Vec<Reading<f64>>| {
        rates
            .into_iter()
            .filter_map(Result::ok)
            .reduce(|a, b| a + b)
    };
    let down = sum(adapters.iter().map(|a| a.receive_bits_per_s).collect());
    let up = sum(adapters.iter().map(|a| a.send_bits_per_s).collect());
    let rates = down.zip(up).ok_or(Unavailable::NotMeasuredYet);
    value(Metric::Net, rates, |(down, up)| {
        format!("↓ {} ↑ {}", bit_rate(down), bit_rate(up))
    })
}

/// Whole numbers, so that the text changes less.
fn bit_rate(bits_per_second: f64) -> String {
    if bits_per_second < 999_500.0 {
        format!("{:.0} Kbps", bits_per_second / 1_000.0)
    } else {
        format!("{:.0} Mbps", bits_per_second / 1_000_000.0)
    }
}

/// The faster of an ASUS PC's two fans, else the fan of the GPU.
fn fan(sample: &PerfSample) -> State {
    if let Some(fans) = cpu(sample).and_then(|cpu| cpu.fans) {
        let fastest = fans.cpu_rpm.into_iter().chain(fans.gpu_rpm).max();
        let fastest = fastest.ok_or(Unavailable::NotReported);
        return value(Metric::Fan, fastest, format::rpm);
    }
    match busiest(sample) {
        None => State::Unavailable(NO_FAN),
        Some(gpu) if gpu.fan_percent == Err(Unavailable::NotReported) && driver_answered(gpu) => {
            State::Unavailable(NO_FAN)
        }
        Some(gpu) => value(Metric::Fan, gpu.fan_percent, format_percent),
    }
}

fn battery(sample: &PerfSample) -> State {
    let charge = sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Battery(battery) => Some(battery.charge_percent),
        _ => None,
    });
    charge.map_or(State::Unavailable(NO_BATTERY), |charge| {
        value(Metric::Battery, charge, format_percent)
    })
}

#[cfg(test)]
mod tests;
