//! Sources of the Performance tool's device samples.
//!
//! [`Sources`] belongs to one thread. Each source is opened on first need and closed by
//! [`Sources::release`]. Names and models are returned but never logged.

mod asus;
mod battery;
mod cores;
mod cpu;
pub(crate) mod devnode;
mod disk;
mod gpu;
pub(crate) mod ioctl;
mod memory;
mod network;
mod pdh;
mod slot;
pub(crate) mod storage_driver;

pub(crate) use asus::fans as asus_fans;
pub(crate) use battery::{BatteryFacts, facts as battery_facts};
pub use cores::core_classes;
pub(crate) use disk::celsius as disk_celsius;
pub(crate) use gpu::adapters;
pub(crate) use gpu::fans as gpu_fans;

use std::collections::HashMap;
use std::marker::PhantomData;

use tt_core::perf::{Demand, DeviceId, DeviceSample, GpuEngines, Reading, Totals};

/// How much of one device has to be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Detail {
    Summary,
    Full,
}

/// The detail level `demand` asks for; `None` if the device is not demanded.
fn wanted(demand: &Demand, id: DeviceId) -> Option<Detail> {
    if demand.device_details == Some(id) {
        Some(Detail::Full)
    } else {
        demand.wants(id).then_some(Detail::Summary)
    }
}

/// Whether any device of a kind, told apart by `is_kind`, is demanded.
fn any_wanted(demand: &Demand, is_kind: impl Fn(DeviceId) -> bool) -> bool {
    demand.device_summaries
        || demand.device_details.is_some_and(&is_kind)
        || [DeviceId::Disk(0), DeviceId::Network(0), DeviceId::Gpu(0)]
            .into_iter()
            .any(|id| is_kind(id) && demand.parts.wants(id))
}

/// Everything the sampler reads devices from. Not `Send`: it holds handles of its thread.
#[derive(Default)]
pub struct Sources {
    cpu: cpu::Cpu,
    disks: disk::Disks,
    network: network::Network,
    gpu: gpu::Gpu,
    battery: battery::Battery,
    _one_thread: PhantomData<*const ()>,
}

impl Sources {
    /// Opens nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// The demanded devices, in the order of the device list.
    pub fn sample_devices(&mut self, demand: &Demand) -> Vec<DeviceSample> {
        let mut out = Vec::new();
        if let Some(detail) = wanted(demand, DeviceId::Cpu) {
            let full = detail == Detail::Full;
            out.push(self.cpu.sample(cpu::Extras {
                power: full || demand.parts.cpu_power,
                heat: full || demand.parts.cpu_heat,
                zones: demand.firmware_zones,
            }));
        }
        if wanted(demand, DeviceId::Memory).is_some() {
            out.push(memory::sample());
        }
        if any_wanted(demand, |id| matches!(id, DeviceId::Disk(_))) {
            self.disks.sample(demand, &mut out);
        }
        if any_wanted(demand, |id| matches!(id, DeviceId::Network(_))) {
            self.network.sample(demand, &mut out);
        }
        if any_wanted(demand, |id| matches!(id, DeviceId::Gpu(_))) {
            self.gpu.sample(demand, &mut out);
        }
        if let Some(detail) = wanted(demand, DeviceId::Battery) {
            out.extend(self.battery.sample(detail));
        }
        out
    }

    /// GPU use by process ID. A PID that is not listed uses no GPU.
    pub fn sample_gpu_processes(&mut self) -> Reading<HashMap<u32, GpuEngines>> {
        self.gpu.processes()
    }

    /// The status line values.
    pub fn sample_totals(&mut self) -> Totals {
        let (memory_used, memory_total) = memory::used_and_total();
        Totals {
            cpu_percent: self.cpu.total(),
            memory_used,
            memory_total,
        }
    }

    /// Closes what `demand` does not need. With no demand everything is closed and NVML
    /// is shut down.
    pub fn release(&mut self, demand: &Demand) {
        let cpu = wanted(demand, DeviceId::Cpu);
        if cpu.is_none() && !demand.processes {
            self.cpu = cpu::Cpu::default();
        } else {
            let full = cpu == Some(Detail::Full);
            self.cpu.close_unused(cpu::Extras {
                power: full || demand.parts.cpu_power,
                heat: full || demand.parts.cpu_heat,
                zones: demand.firmware_zones,
            });
        }
        if !any_wanted(demand, |id| matches!(id, DeviceId::Disk(_))) {
            self.disks = disk::Disks::default();
        }
        if !any_wanted(demand, |id| matches!(id, DeviceId::Network(_))) {
            self.network = network::Network::default();
        }
        let gpu = any_wanted(demand, |id| matches!(id, DeviceId::Gpu(_)));
        if !gpu && !demand.processes {
            self.gpu = gpu::Gpu::default();
        } else if !matches!(demand.device_details, Some(DeviceId::Gpu(_)))
            && !demand.parts.gpu_sensors
        {
            self.gpu.release_vendor();
        }
        self.gpu.hold_vendor(demand);
        if wanted(demand, DeviceId::Battery).is_none() {
            self.battery = battery::Battery::default();
        }
    }

    /// Forgets failures, so that failed sources are opened again on next use.
    pub fn retry(&mut self) {
        self.cpu.retry();
        self.disks.retry();
        self.gpu.retry();
    }
}

#[cfg(test)]
mod tests;
