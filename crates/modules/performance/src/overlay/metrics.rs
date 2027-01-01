//! The overlay's metrics, ordering, formatting, accent colours and sample extraction.

use tt_core::perf::fps::{FpsAccess, FpsReading};
use tt_core::perf::{
    CpuSample, CpuTemperature, DeviceData, GpuSample, PerfSample, Reading, Unavailable,
    busiest_adapter,
};
use tt_core::settings::{Overlay, OverlayAccent, OverlayLayout};

use crate::format;
use crate::fps::{FpsSnapshot, Problem};

/// Threshold at which CPU/GPU load highlights under `OverlayAccent::Load`.
pub const HIGH_LOAD_PERCENT: f32 = 90.0;
/// Frame duration threshold (ms) marked with a slow-frame triangle in Traces.
pub const SLOW_FRAME_MS: f32 = 33.3;

const FALLBACK_RAM_BYTES: f32 = 32.0 * 1024.0 * 1024.0 * 1024.0;
const FALLBACK_VRAM_BYTES: f32 = 16.0 * 1024.0 * 1024.0 * 1024.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|metric| metric.id() == id)
    }

    /// Index into `Metric::ALL`, also used for icon selection in Slint.
    pub fn icon_kind(self) -> i32 {
        match self {
            Self::Fps => 0,
            Self::FrameTime => 1,
            Self::Low1 => 2,
            Self::Cpu => 3,
            Self::Gpu => 4,
            Self::CpuTemp => 5,
            Self::GpuTemp => 6,
            Self::CpuPower => 7,
            Self::GpuPower => 8,
            Self::Ram => 9,
            Self::Vram => 10,
            Self::Net => 11,
            Self::Fan => 12,
            Self::Battery => 13,
        }
    }

    /// The text before the value. CPU temperature is `Zone` where only a thermal zone gives it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Fps => "FPS",
            Self::FrameTime => "Frame",
            Self::Low1 => "1% low",
            Self::Cpu => "CPU",
            Self::Gpu => "GPU",
            Self::CpuTemp => "CPU temp",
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

    /// The widest value, for a field that keeps its width. FPS and 1% low reserve three
    /// digits until a fourth is needed (`four_digit_fps`).
    pub fn widest(self, four_digit_fps: bool) -> &'static str {
        match self {
            Self::Fps | Self::Low1 if four_digit_fps => "9999",
            Self::Fps | Self::Low1 => "999",
            Self::FrameTime => "999.9 ms",
            Self::Cpu | Self::Gpu | Self::Battery => "100%",
            Self::CpuTemp | Self::GpuTemp => "100°C",
            Self::CpuPower | Self::GpuPower => "999 W",
            Self::Ram | Self::Vram => "999.9 GB",
            Self::Net => "↓ 9999 Mbps ↑ 9999 Mbps",
            Self::Fan => "9999 rpm",
        }
    }

    /// Stable graph ceiling when no device-specific capacity is reported.
    pub fn default_ceiling(self) -> f32 {
        match self {
            Self::Fps | Self::Low1 => 240.0,
            Self::FrameTime => 50.0,
            Self::Cpu | Self::Gpu | Self::Battery => 100.0,
            Self::CpuTemp | Self::GpuTemp => 120.0,
            Self::CpuPower => 250.0,
            Self::GpuPower => 600.0,
            Self::Ram => FALLBACK_RAM_BYTES,
            Self::Vram => FALLBACK_VRAM_BYTES,
            Self::Net => 1000.0,
            Self::Fan => 6000.0,
        }
    }

    /// Range description for screen readers on Traces graphs.
    pub fn range_label(self, ceiling: f32) -> String {
        match self {
            Self::Fps | Self::Low1 => "0 to 240 fps".to_owned(),
            Self::FrameTime => "0 to 50 ms".to_owned(),
            Self::Cpu | Self::Gpu | Self::Battery => "0 to 100%".to_owned(),
            Self::CpuTemp | Self::GpuTemp => "0 to 120°C".to_owned(),
            Self::CpuPower => "0 to 250 W".to_owned(),
            Self::GpuPower => "0 to 600 W".to_owned(),
            Self::Ram | Self::Vram => format!("0 to {}", format::bytes(ceiling.max(0.0) as u64)),
            Self::Net => "0 to 1000 Mbps download and upload".to_owned(),
            Self::Fan if ceiling <= 100.5 => "0 to 100%".to_owned(),
            Self::Fan => "0 to 6000 rpm".to_owned(),
        }
    }

    /// RGB colour for label, icon and plot according to `accent`.
    pub fn accent_rgb(self, accent: OverlayAccent, load_high: bool) -> [u8; 3] {
        match accent {
            OverlayAccent::Single => [0x87, 0xEF, 0xCB],
            OverlayAccent::Load => {
                if load_high {
                    [0xFF, 0xAD, 0x93]
                } else {
                    [0xD9, 0xE2, 0xEF]
                }
            }
            OverlayAccent::Metric => match self {
                Self::Fps | Self::Low1 => [0x87, 0xEF, 0xCB],
                Self::FrameTime => [0xFF, 0xE5, 0x95],
                Self::Cpu | Self::CpuTemp | Self::CpuPower => [0x8C, 0xBA, 0xFF],
                Self::Gpu | Self::GpuTemp | Self::GpuPower => [0xFF, 0x9E, 0x93],
                Self::Ram | Self::Vram => [0xDA, 0xB0, 0xFF],
                Self::Net => [0x86, 0xE3, 0xF5],
                Self::Fan => [0xFF, 0xD6, 0x99],
                Self::Battery => [0xB4, 0xED, 0x91],
            },
        }
    }

    /// Comes from the frame capture.
    pub(crate) fn is_fps(self) -> bool {
        matches!(self, Self::Fps | Self::FrameTime | Self::Low1)
    }
}

/// All 14 known metrics in the order stored in `settings.order`. Unknown ids and duplicates
/// are ignored visually, and any newly known metrics are appended once in [`Metric::ALL`] order.
pub fn ordered(settings: &Overlay) -> Vec<Metric> {
    let mut list = Vec::with_capacity(Metric::ALL.len());
    for id in &settings.order {
        if let Some(metric) = Metric::from_id(id)
            && !list.contains(&metric)
        {
            list.push(metric);
        }
    }
    for metric in Metric::ALL {
        if !list.contains(&metric) {
            list.push(metric);
        }
    }
    list
}

/// The chosen metrics in display order. Other ids in the file are ignored.
pub fn chosen(settings: &Overlay) -> Vec<Metric> {
    ordered(settings)
        .into_iter()
        .filter(|metric| settings.metrics.iter().any(|id| id == metric.id()))
        .collect()
}

/// Graphs belong to Traces only.
pub fn is_graphed(settings: &Overlay, metric: Metric) -> bool {
    settings.layout == OverlayLayout::Traces && settings.graphs.iter().any(|id| id == metric.id())
}

/// Numeric reading attached to a [`Value`] for Traces history plotting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SampleValue {
    Scalar {
        value: f32,
        ceiling: f32,
        slow: bool,
    },
    Dual {
        primary: f32,
        secondary: f32,
        ceiling: f32,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    pub label: &'static str,
    pub text: String,
    pub plot: Option<SampleValue>,
    /// True when CPU or GPU utilization reaches [`HIGH_LOAD_PERCENT`].
    pub load_high: bool,
    /// True when FPS or 1% low needs four digits.
    pub four_digit: bool,
}

impl Value {
    /// Simple constructor for tests and callers without plot data.
    pub fn plain(label: &'static str, text: String) -> Self {
        Self {
            label,
            text,
            plot: None,
            load_high: false,
            four_digit: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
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
        Metric::Cpu => cpu(sample).map(|c| read_load(metric, c.total)),
        Metric::CpuTemp => cpu(sample).map(cpu_temperature),
        Metric::CpuPower => cpu(sample).map(|c| match c.power_watts {
            Err(Unavailable::NoPowerMeter) => State::Unavailable(NO_CPU_POWER),
            watts => read_scalar(metric, watts, format_watts, metric.default_ceiling()),
        }),
        Metric::Ram => memory(sample).map(|(used, total)| {
            let ceiling = total
                .ok()
                .filter(|&bytes| bytes > 0)
                .map_or(FALLBACK_RAM_BYTES, |bytes| bytes as f32);
            match used {
                Ok(bytes) => State::Value(Value {
                    label: metric.label(),
                    text: format_memory_bytes(bytes),
                    plot: Some(SampleValue::Scalar {
                        value: bytes as f32,
                        ceiling,
                        slow: false,
                    }),
                    load_high: false,
                    four_digit: false,
                }),
                Err(_) => State::Missing(metric.label()),
            }
        }),
        Metric::Gpu => Some(gpu_load(sample)),
        Metric::GpuTemp => Some(gpu_temperature(sample)),
        Metric::GpuPower => Some(gpu_power(sample)),
        Metric::Vram => Some(vram(sample)),
        Metric::Net => Some(network(sample)),
        Metric::Fan => Some(fan(sample)),
        Metric::Battery => Some(battery(sample)),
        Metric::Fps | Metric::FrameTime | Metric::Low1 => None,
    };
    state.unwrap_or(State::Missing(metric.label()))
}

/// What the capture says about one of the FPS metrics.
pub(crate) fn read_fps(metric: Metric, reading: FpsReading) -> State {
    match metric {
        Metric::Fps => match reading.fps {
            Some(fps) => State::Value(Value {
                label: metric.label(),
                text: format_fps(fps),
                plot: Some(SampleValue::Scalar {
                    value: fps as f32,
                    ceiling: metric.default_ceiling(),
                    slow: false,
                }),
                load_high: false,
                four_digit: fps >= 999.5,
            }),
            None => State::Missing(metric.label()),
        },
        Metric::FrameTime => match reading.frame_ms {
            Some(ms) => {
                let plotted = reading.max_frame_ms.unwrap_or(ms) as f32;
                State::Value(Value {
                    label: metric.label(),
                    text: format_frame_ms(ms),
                    plot: Some(SampleValue::Scalar {
                        value: plotted,
                        ceiling: metric.default_ceiling(),
                        slow: plotted > SLOW_FRAME_MS,
                    }),
                    load_high: false,
                    four_digit: false,
                })
            }
            None => State::Missing(metric.label()),
        },
        Metric::Low1 => match reading.low1 {
            Some(fps) => State::Value(Value {
                label: metric.label(),
                text: format_fps(fps),
                plot: Some(SampleValue::Scalar {
                    value: fps as f32,
                    ceiling: metric.default_ceiling(),
                    slow: false,
                }),
                load_high: false,
                four_digit: fps >= 999.5,
            }),
            None => State::Missing(metric.label()),
        },
        _ => State::Missing(metric.label()),
    }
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

fn read_load(metric: Metric, read: Reading<f32>) -> State {
    match read {
        Ok(percent) => State::Value(Value {
            label: metric.label(),
            text: format_percent(percent),
            plot: Some(SampleValue::Scalar {
                value: percent.clamp(0.0, 100.0),
                ceiling: 100.0,
                slow: false,
            }),
            load_high: percent >= HIGH_LOAD_PERCENT,
            four_digit: false,
        }),
        Err(_) => State::Missing(metric.label()),
    }
}

fn read_scalar(
    metric: Metric,
    read: Reading<f32>,
    text: impl FnOnce(f32) -> String,
    ceiling: f32,
) -> State {
    match read {
        Ok(value) => State::Value(Value {
            label: metric.label(),
            text: text(value),
            plot: Some(SampleValue::Scalar {
                value: value.max(0.0),
                ceiling,
                slow: false,
            }),
            load_high: false,
            four_digit: false,
        }),
        Err(_) => State::Missing(metric.label()),
    }
}

pub(crate) fn format_fps(fps: f64) -> String {
    if fps >= 9999.5 {
        ">9999".to_owned()
    } else {
        format!("{:.0}", fps.max(0.0))
    }
}

pub(crate) fn format_frame_ms(ms: f64) -> String {
    if ms >= 999.95 {
        ">999.9 ms".to_owned()
    } else {
        format!("{:.1} ms", ms.max(0.0))
    }
}

fn format_percent(percent: f32) -> String {
    format!("{:.0}%", percent.clamp(0.0, 100.0))
}

fn format_celsius(celsius: f32) -> String {
    if celsius >= 999.5 {
        ">999°C".to_owned()
    } else {
        format!("{celsius:.0}°C")
    }
}

fn format_watts(watts: f32) -> String {
    if watts >= 999.5 {
        ">999 W".to_owned()
    } else {
        format!("{:.0} W", watts.max(0.0))
    }
}

fn format_memory_bytes(bytes: u64) -> String {
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    const TIB: f64 = GIB * 1024.0;
    let gib = bytes as f64 / GIB;
    if gib >= 999.95 {
        let tib = bytes as f64 / TIB;
        if tib >= 999.95 {
            ">999.9 TB".to_owned()
        } else {
            format!("{tib:.1} TB")
        }
    } else {
        format::bytes(bytes)
    }
}

fn format_rpm(rpm: u32) -> String {
    if rpm > 9999 {
        ">9999 rpm".to_owned()
    } else {
        format::rpm(rpm)
    }
}

fn cpu(sample: &PerfSample) -> Option<&CpuSample> {
    sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Cpu(cpu) => Some(cpu),
        _ => None,
    })
}

fn memory(sample: &PerfSample) -> Option<(Reading<u64>, Reading<u64>)> {
    sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Memory(memory) => Some((memory.used, memory.total)),
        _ => None,
    })
}

fn cpu_temperature(cpu: &CpuSample) -> State {
    // only a PC with the ASUS driver has fans here, and its sensor is the processor's
    let label = if cpu.fans.is_some() {
        "CPU temp"
    } else {
        "Zone"
    };
    let read = match &cpu.temperature {
        Ok(CpuTemperature::Asus(celsius)) => Some(("CPU temp", *celsius)),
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
            plot: Some(SampleValue::Scalar {
                value: celsius.max(0.0),
                ceiling: Metric::CpuTemp.default_ceiling(),
                slow: false,
            }),
            load_high: false,
            four_digit: false,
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
        Some(gpu) if !none => read_load(Metric::Gpu, gpu.utilization),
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
        Some(gpu) => read_scalar(
            Metric::GpuTemp,
            gpu.temperature,
            format_celsius,
            Metric::GpuTemp.default_ceiling(),
        ),
    }
}

fn gpu_power(sample: &PerfSample) -> State {
    match busiest(sample) {
        None => State::Unavailable(NO_GPU),
        Some(gpu) if gpu.power_watts == Err(Unavailable::NotReported) && driver_answered(gpu) => {
            State::Unavailable(NO_GPU_POWER)
        }
        Some(gpu) => read_scalar(
            Metric::GpuPower,
            gpu.power_watts,
            format_watts,
            Metric::GpuPower.default_ceiling(),
        ),
    }
}

fn vram(sample: &PerfSample) -> State {
    match busiest(sample) {
        None => State::Unavailable(NO_GPU),
        Some(gpu) if gpu.dedicated_used == Err(Unavailable::NotReported) => {
            State::Unavailable(NO_VRAM)
        }
        Some(gpu) => {
            let ceiling = gpu
                .dedicated_total
                .ok()
                .filter(|&bytes| bytes > 0)
                .map_or(FALLBACK_VRAM_BYTES, |bytes| bytes as f32);
            match gpu.dedicated_used {
                Ok(bytes) => State::Value(Value {
                    label: Metric::Vram.label(),
                    text: format_memory_bytes(bytes),
                    plot: Some(SampleValue::Scalar {
                        value: bytes as f32,
                        ceiling,
                        slow: false,
                    }),
                    load_high: false,
                    four_digit: false,
                }),
                Err(_) => State::Missing(Metric::Vram.label()),
            }
        }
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
    match down.zip(up) {
        Some((down, up)) => State::Value(Value {
            label: Metric::Net.label(),
            text: format!("↓ {} ↑ {}", bit_rate(down), bit_rate(up)),
            plot: Some(SampleValue::Dual {
                primary: (down / 1_000_000.0).max(0.0) as f32,
                secondary: (up / 1_000_000.0).max(0.0) as f32,
                ceiling: Metric::Net.default_ceiling(),
            }),
            load_high: false,
            four_digit: false,
        }),
        None => State::Missing(Metric::Net.label()),
    }
}

/// Whole numbers with engineering units so the text never overflows its reserved slot.
fn bit_rate(bits_per_second: f64) -> String {
    let bps = bits_per_second.max(0.0);
    if bps < 999_500.0 {
        format!("{:.0} Kbps", bps / 1_000.0)
    } else if bps < 9_999_500_000.0 {
        format!("{:.0} Mbps", bps / 1_000_000.0)
    } else if bps < 9_999_500_000_000.0 {
        format!("{:.0} Gbps", bps / 1_000_000_000.0)
    } else {
        ">9999 Gbps".to_owned()
    }
}

/// The faster of an ASUS PC's two fans, else the fan of the GPU.
fn fan(sample: &PerfSample) -> State {
    if let Some(fans) = cpu(sample).and_then(|cpu| cpu.fans) {
        let fastest = fans.cpu_rpm.into_iter().chain(fans.gpu_rpm).max();
        return match fastest {
            Some(rpm) => State::Value(Value {
                label: Metric::Fan.label(),
                text: format_rpm(rpm),
                plot: Some(SampleValue::Scalar {
                    value: rpm as f32,
                    ceiling: Metric::Fan.default_ceiling(),
                    slow: false,
                }),
                load_high: false,
                four_digit: false,
            }),
            None => State::Missing(Metric::Fan.label()),
        };
    }
    match busiest(sample) {
        None => State::Unavailable(NO_FAN),
        Some(gpu) if gpu.fan_percent == Err(Unavailable::NotReported) && driver_answered(gpu) => {
            State::Unavailable(NO_FAN)
        }
        Some(gpu) => read_scalar(Metric::Fan, gpu.fan_percent, format_percent, 100.0),
    }
}

fn battery(sample: &PerfSample) -> State {
    let charge = sample.devices.iter().find_map(|device| match &device.data {
        DeviceData::Battery(battery) => Some(battery.charge_percent),
        _ => None,
    });
    charge.map_or(State::Unavailable(NO_BATTERY), |charge| {
        read_scalar(Metric::Battery, charge, format_percent, 100.0)
    })
}

#[cfg(test)]
mod tests;
