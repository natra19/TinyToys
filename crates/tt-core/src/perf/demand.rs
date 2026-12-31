//! Which sources the sampler has to read. The default is nothing.

use super::DeviceId;

/// Single sources, for a consumer that does not show every device. Devices read this way
/// come as summaries, with the values named here filled in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Parts {
    pub cpu: bool,
    /// Temperature, and the fans of an ASUS PC.
    pub cpu_heat: bool,
    pub cpu_power: bool,
    pub memory: bool,
    /// Activity and throughput of every disk, from the Windows counters only: no disk is
    /// opened and its driver is asked nothing.
    pub disk: bool,
    pub network: bool,
    /// Load and memory counters of every adapter.
    pub gpu: bool,
    /// Driver values of the busiest adapter, under the no-wake rule.
    pub gpu_sensors: bool,
    pub battery: bool,
}

impl Parts {
    /// Whether a device of this kind is read.
    pub fn wants(self, id: DeviceId) -> bool {
        match id {
            DeviceId::Cpu => self.cpu || self.cpu_heat || self.cpu_power,
            DeviceId::Memory => self.memory,
            DeviceId::Disk(_) => self.disk,
            DeviceId::Network(_) => self.network,
            DeviceId::Gpu(_) => self.gpu || self.gpu_sensors,
            DeviceId::Battery => self.battery,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            cpu: self.cpu || other.cpu,
            cpu_heat: self.cpu_heat || other.cpu_heat,
            cpu_power: self.cpu_power || other.cpu_power,
            memory: self.memory || other.memory,
            disk: self.disk || other.disk,
            network: self.network || other.network,
            gpu: self.gpu || other.gpu,
            gpu_sensors: self.gpu_sensors || other.gpu_sensors,
            battery: self.battery || other.battery,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Demand {
    /// Process snapshot, per-process GPU counters and the status line totals.
    pub processes: bool,
    /// The plain process snapshot: names, CPU time and memory. No process is opened and no
    /// per-process GPU counter is read.
    pub process_snapshot: bool,
    /// The TCP and UDP endpoint tables. Their process names come from the plain snapshot.
    pub connections: bool,
    /// A summary of every listed device, for the sparklines.
    pub device_summaries: bool,
    /// Everything about one device.
    pub device_details: Option<DeviceId>,
    pub parts: Parts,
    /// Permission, not a source: the processor's temperature may come from the firmware's
    /// thermal zones. Set only together with a demand for that temperature.
    pub firmware_zones: bool,
    /// Permission: a disk on a vendor's storage driver may be asked for its temperature.
    /// Set only together with a demand for a disk's details.
    pub vendor_disks: bool,
}

impl Demand {
    /// With no demand the sampler blocks without a timer.
    pub fn is_nothing(&self) -> bool {
        *self == Self::default()
    }

    /// Whether the processes are listed at all.
    pub fn wants_process_list(&self) -> bool {
        self.processes || self.process_snapshot || self.connections
    }

    /// Whether the device is read at all.
    pub fn wants(&self, id: DeviceId) -> bool {
        self.device_summaries || self.device_details == Some(id) || self.parts.wants(id)
    }

    /// What reads enough for both. Only one consumer may ask for device details; those of
    /// `self` win.
    pub fn merged(self, other: Self) -> Self {
        Self {
            processes: self.processes || other.processes,
            process_snapshot: self.process_snapshot || other.process_snapshot,
            connections: self.connections || other.connections,
            device_summaries: self.device_summaries || other.device_summaries,
            device_details: self.device_details.or(other.device_details),
            parts: self.parts.union(other.parts),
            firmware_zones: self.firmware_zones || other.firmware_zones,
            vendor_disks: self.vendor_disks || other.vendor_disks,
        }
    }
}
