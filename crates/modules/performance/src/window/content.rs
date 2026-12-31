//! What one device shows: its series, its graphs and its texts. No window types.

use tt_core::perf::{CpuTemperature, DeviceData, DeviceId, DeviceSample, Reading, Unavailable};

use crate::format::{MISSING, bits_per_second, bytes, bytes_per_second, celsius, percent, watts};

pub(crate) mod tiles;

pub(crate) use tiles::{THERMAL_NOTE, tiles};

/// One series a device can graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Series {
    Total,
    Core(u16),
    Power,
    Temperature,
    Memory,
    Active,
    Read,
    Write,
    Receive,
    Send,
    /// Receive plus send, for the sparkline.
    Traffic,
    Utilization,
    Dedicated,
    Charge,
}

impl Series {
    pub(crate) fn text(self, value: f64) -> String {
        match self {
            Self::Total | Self::Core(_) | Self::Active | Self::Utilization | Self::Charge => {
                percent(value as f32)
            }
            Self::Power => watts(value as f32),
            Self::Temperature => celsius(value as f32),
            Self::Memory | Self::Dedicated => bytes(value as u64),
            Self::Read | Self::Write => bytes_per_second(value),
            Self::Receive | Self::Send | Self::Traffic => bits_per_second(value),
        }
    }
}

/// How the axis of a series is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Axis {
    Percent,
    /// The device's total, in bytes; rounded up from the data when unknown.
    Total(Option<u64>),
    /// Disk rates: the highest of `Read` and `Write`, rounded.
    DiskRate,
    /// Network rates: the highest of `Receive`, `Send` and their sum, rounded.
    NetworkRate,
    Watts,
    Degrees,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct GraphSpec {
    pub(crate) series: Series,
    pub(crate) title: &'static str,
    pub(crate) axis: Axis,
    /// A large graph, one under the other; else in the row below.
    pub(crate) main: bool,
}

fn spec(series: Series, title: &'static str, axis: Axis, main: bool) -> GraphSpec {
    GraphSpec {
        series,
        title,
        axis,
        main,
    }
}

/// The id used in `perf-device-<id>` and `perf-graph-<id>`.
pub(crate) fn device_id(id: DeviceId) -> String {
    match id {
        DeviceId::Cpu => "cpu".to_owned(),
        DeviceId::Memory => "memory".to_owned(),
        DeviceId::Disk(number) => format!("disk-{number}"),
        DeviceId::Network(luid) => format!("network-{luid}"),
        DeviceId::Gpu(luid) => format!("gpu-{luid}"),
        DeviceId::Battery => "battery".to_owned(),
    }
}

/// The icon number the rail knows.
pub(crate) fn kind(id: DeviceId) -> i32 {
    match id {
        DeviceId::Cpu => 0,
        DeviceId::Memory => 1,
        DeviceId::Disk(_) => 2,
        DeviceId::Network(_) => 3,
        DeviceId::Gpu(_) => 4,
        DeviceId::Battery => 5,
    }
}

fn number<T: Copy + Into<f64>>(value: Reading<T>) -> Reading<f64> {
    value.map(Into::into)
}

/// The graphed value of a temperature: the sensor, or the highest zone.
fn degrees(temperature: &Reading<CpuTemperature>) -> Reading<f64> {
    match temperature {
        Ok(CpuTemperature::Asus(value)) => Ok(f64::from(*value)),
        Ok(CpuTemperature::ThermalZones(zones)) => zones
            .iter()
            .map(|zone| f64::from(zone.celsius))
            .reduce(f64::max)
            .ok_or(Unavailable::NotReported),
        Err(reason) => Err(*reason),
    }
}

/// Every value of the sample that has a history.
pub(crate) fn values(sample: &DeviceSample) -> Vec<(Series, Reading<f64>)> {
    match &sample.data {
        DeviceData::Cpu(cpu) => {
            let mut all = vec![
                (Series::Total, number(cpu.total)),
                (Series::Power, number(cpu.power_watts)),
                (Series::Temperature, degrees(&cpu.temperature)),
            ];
            if let Ok(cores) = &cpu.per_core {
                all.extend(cores.iter().enumerate().map(|(at, &value)| {
                    (
                        Series::Core(at as u16),
                        Ok::<f64, Unavailable>(value.into()),
                    )
                }));
            }
            all
        }
        DeviceData::Memory(memory) => vec![(Series::Memory, memory.used.map(|v| v as f64))],
        DeviceData::Disk(disk) => vec![
            (Series::Active, number(disk.active_percent)),
            (Series::Read, disk.read_bytes_per_s),
            (Series::Write, disk.write_bytes_per_s),
        ],
        DeviceData::Network(net) => vec![
            (Series::Receive, net.receive_bits_per_s),
            (Series::Send, net.send_bits_per_s),
            (
                Series::Traffic,
                traffic(net.receive_bits_per_s, net.send_bits_per_s),
            ),
        ],
        DeviceData::Gpu(gpu) => vec![
            (Series::Utilization, number(gpu.utilization)),
            (Series::Dedicated, gpu.dedicated_used.map(|v| v as f64)),
        ],
        DeviceData::Battery(battery) => vec![(Series::Charge, number(battery.charge_percent))],
    }
}

fn traffic(receive: Reading<f64>, send: Reading<f64>) -> Reading<f64> {
    Ok(receive? + send?)
}

/// The series of the rail entry, its sparkline and its axis.
pub(crate) fn summary(sample: &DeviceSample) -> (Series, Axis) {
    match &sample.data {
        DeviceData::Cpu(_) => (Series::Total, Axis::Percent),
        DeviceData::Memory(m) => (Series::Memory, Axis::Total(m.total.ok())),
        DeviceData::Disk(_) => (Series::Active, Axis::Percent),
        DeviceData::Network(_) => (Series::Traffic, Axis::NetworkRate),
        DeviceData::Gpu(_) => (Series::Utilization, Axis::Percent),
        DeviceData::Battery(_) => (Series::Charge, Axis::Percent),
    }
}

pub(crate) fn graphs(sample: &DeviceSample) -> Vec<GraphSpec> {
    match &sample.data {
        DeviceData::Cpu(cpu) => {
            let temperature = match cpu.temperature {
                Ok(CpuTemperature::Asus(_)) => "CPU temperature",
                _ => "Thermal zone",
            };
            vec![
                spec(Series::Total, "Utilization", Axis::Percent, true),
                spec(Series::Power, "Package power", Axis::Watts, false),
                spec(Series::Temperature, temperature, Axis::Degrees, false),
            ]
        }
        DeviceData::Memory(m) => vec![spec(
            Series::Memory,
            "In use",
            Axis::Total(m.total.ok()),
            true,
        )],
        DeviceData::Disk(_) => vec![
            spec(Series::Active, "Active time", Axis::Percent, true),
            spec(Series::Read, "Read", Axis::DiskRate, false),
            spec(Series::Write, "Write", Axis::DiskRate, false),
        ],
        DeviceData::Network(_) => vec![
            spec(Series::Receive, "Receive", Axis::NetworkRate, true),
            spec(Series::Send, "Send", Axis::NetworkRate, true),
        ],
        DeviceData::Gpu(gpu) => vec![
            spec(Series::Utilization, "Utilization", Axis::Percent, true),
            spec(
                Series::Dedicated,
                "Dedicated memory",
                Axis::Total(gpu.dedicated_total.ok()),
                false,
            ),
        ],
        DeviceData::Battery(_) => vec![spec(Series::Charge, "Charge", Axis::Percent, true)],
    }
}

/// The second line of the rail entry.
pub(crate) fn rail_value(sample: &DeviceSample) -> String {
    if asleep(sample) {
        return "Asleep".to_owned();
    }
    let (series, _) = summary(sample);
    values(sample)
        .into_iter()
        .find(|(s, _)| *s == series)
        .and_then(|(_, value)| value.ok())
        .map_or_else(|| MISSING.to_owned(), |value| series.text(value))
}

/// A sleeping GPU shows only its message.
pub(crate) fn asleep(sample: &DeviceSample) -> bool {
    matches!(&sample.data, DeviceData::Gpu(gpu) if gpu.utilization == Err(Unavailable::Asleep))
}

pub(crate) fn subtitle(sample: &DeviceSample) -> String {
    match &sample.data {
        DeviceData::Disk(disk) => disk.model.clone().unwrap_or_default(),
        DeviceData::Network(net) => net.adapter.clone(),
        DeviceData::Cpu(cpu) => cpu.model.clone().unwrap_or_else(|_| {
            cpu.per_core.as_ref().map_or_else(
                |_| String::new(),
                |cores| format!("{} logical processors", cores.len()),
            )
        }),
        _ => String::new(),
    }
}
