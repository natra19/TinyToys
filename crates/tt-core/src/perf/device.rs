//! Device samples of the Performance tab.

use std::fmt;
use std::time::{Duration, Instant};

use super::{Connections, ProcessList, Reading};

/// Stable across samples. The order is that of the device list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DeviceId {
    #[default]
    Cpu,
    Memory,
    /// The physical disk number.
    Disk(u32),
    /// The interface LUID.
    Network(u64),
    /// The adapter LUID.
    Gpu(u64),
    Battery,
}

#[derive(Clone, PartialEq)]
pub struct DeviceSample {
    pub id: DeviceId,
    /// Shown in the list. Never log it.
    pub name: String,
    pub data: DeviceData,
}

/// In a summary only the values with a graph or sparkline have to be read; the others are
/// `Err(NotReported)` until the device's details are demanded.
#[derive(Clone, Debug, PartialEq)]
pub enum DeviceData {
    Cpu(CpuSample),
    Memory(MemorySample),
    Disk(DiskSample),
    Network(NetworkSample),
    Gpu(GpuSample),
    Battery(BatterySample),
}

#[derive(Clone, PartialEq)]
pub struct ThermalZone {
    pub name: String,
    pub celsius: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CpuTemperature {
    /// Read from the ASUS driver.
    Asus(f32),
    /// Firmware thermal zones, at least one; they may not be the processor.
    ThermalZones(Vec<ThermalZone>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsusFans {
    pub cpu_rpm: Reading<u32>,
    pub gpu_rpm: Reading<u32>,
}

#[derive(Clone, PartialEq)]
pub struct CpuSample {
    /// The processor's name string.
    pub model: Reading<String>,
    /// Percent, 0 to 100.
    pub total: Reading<f32>,
    /// Percent per logical processor.
    pub per_core: Reading<Vec<f32>>,
    pub clock_mhz: Reading<u32>,
    pub power_watts: Reading<f32>,
    pub temperature: Reading<CpuTemperature>,
    /// `None` on a PC without the ASUS driver: there are no fan tiles.
    pub fans: Option<AsusFans>,
    pub processes: Reading<u32>,
    pub threads: Reading<u32>,
    pub uptime: Reading<Duration>,
}

/// Bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemorySample {
    pub used: Reading<u64>,
    pub total: Reading<u64>,
    pub available: Reading<u64>,
    pub committed: Reading<u64>,
    pub commit_limit: Reading<u64>,
    pub cached: Reading<u64>,
}

#[derive(Clone, PartialEq)]
pub struct DiskSample {
    /// Never log it.
    pub model: Reading<String>,
    pub active_percent: Reading<f32>,
    pub read_bytes_per_s: Reading<f64>,
    pub write_bytes_per_s: Reading<f64>,
    pub temperature: Reading<f32>,
}

#[derive(Clone, PartialEq)]
pub struct NetworkSample {
    /// Never log it.
    pub adapter: String,
    pub link_bits_per_s: Reading<u64>,
    pub receive_bits_per_s: Reading<f64>,
    pub send_bits_per_s: Reading<f64>,
}

/// A sleeping GPU has `Err(Asleep)` in every field.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GpuSample {
    /// Busiest engine, percent.
    pub utilization: Reading<f32>,
    pub dedicated_used: Reading<u64>,
    pub dedicated_total: Reading<u64>,
    pub temperature: Reading<f32>,
    pub power_watts: Reading<f32>,
    pub clock_mhz: Reading<u32>,
    pub fan_percent: Reading<f32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatteryState {
    Charging,
    Discharging,
    /// Plugged in and neither.
    Idle,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BatterySample {
    pub charge_percent: Reading<f32>,
    pub state: Reading<BatteryState>,
    /// Charge or discharge rate, positive either way.
    pub rate_watts: Reading<f32>,
    pub design_mwh: Reading<u64>,
    pub full_mwh: Reading<u64>,
    pub cycles: Reading<u32>,
}

/// The status line values.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Totals {
    pub cpu_percent: Reading<f32>,
    pub memory_used: Reading<u64>,
    pub memory_total: Reading<u64>,
}

/// What one tick of the sampler read. Parts that were not demanded are `None` or empty.
#[derive(Clone, Debug, PartialEq)]
pub struct PerfSample {
    pub at: Instant,
    /// `Err` when the list cannot be read: keep the last one and mark it stale.
    /// Present for a full list and for a plain snapshot.
    pub processes: Option<Reading<ProcessList>>,
    pub totals: Option<Totals>,
    pub devices: Vec<DeviceSample>,
    /// `Err` when none of the endpoint tables can be read.
    pub connections: Option<Reading<Connections>>,
}

/// Leaves out the name.
impl fmt::Debug for DeviceSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceSample")
            .field("id", &self.id)
            .field("data", &self.data)
            .finish_non_exhaustive()
    }
}

/// Leaves out the name.
impl fmt::Debug for ThermalZone {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ThermalZone")
            .field("celsius", &self.celsius)
            .finish_non_exhaustive()
    }
}

/// Leaves out the model.
impl fmt::Debug for CpuSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CpuSample")
            .field("total", &self.total)
            .field("per_core", &self.per_core)
            .field("clock_mhz", &self.clock_mhz)
            .field("power_watts", &self.power_watts)
            .field("temperature", &self.temperature)
            .field("fans", &self.fans)
            .field("processes", &self.processes)
            .field("threads", &self.threads)
            .field("uptime", &self.uptime)
            .finish_non_exhaustive()
    }
}

/// Leaves out the model.
impl fmt::Debug for DiskSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiskSample")
            .field("active_percent", &self.active_percent)
            .field("read_bytes_per_s", &self.read_bytes_per_s)
            .field("write_bytes_per_s", &self.write_bytes_per_s)
            .field("temperature", &self.temperature)
            .finish_non_exhaustive()
    }
}

/// Leaves out the adapter.
impl fmt::Debug for NetworkSample {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NetworkSample")
            .field("link_bits_per_s", &self.link_bits_per_s)
            .field("receive_bits_per_s", &self.receive_bits_per_s)
            .field("send_bits_per_s", &self.send_bits_per_s)
            .finish_non_exhaustive()
    }
}
