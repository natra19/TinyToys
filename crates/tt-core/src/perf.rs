//! Plain sample types of the Performance tool: `tt-win` fills them, the module uses them.
//! Counters are raw and cumulative; rates are computed from two samples.
//! The System info tab has its own types, in `system`.

mod connection;
mod cores;
mod demand;
mod device;
mod file_users;
pub mod fps;
mod process;
mod reading;
pub mod system;

pub use connection::{Connections, Endpoint, Protocol, TcpState};
pub use cores::{CoreClass, CoreClasses, LogicalProcessor};
pub use demand::{Demand, Parts};
pub use device::{
    AsusFans, BatterySample, BatteryState, CpuSample, CpuTemperature, DeviceData, DeviceId,
    DeviceSample, DiskSample, GpuSample, MemorySample, NetworkSample, PerfSample, ThermalZone,
    Totals,
};
pub use file_users::{AppKind, FileUser};
pub use process::{
    Account, GpuEngines, Priority, ProcessDetails, ProcessFacts, ProcessIdentity, ProcessList,
    ProcessRecord,
};
pub use reading::{Reading, Unavailable};

/// Which adapter "the GPU" is: the highest load, the first of equals. Adapters without a
/// load, such as sleeping ones, do not count.
pub fn busiest_adapter<K, L: PartialOrd + Copy>(
    adapters: impl Iterator<Item = (K, Option<L>)>,
) -> Option<K> {
    let mut best: Option<(K, L)> = None;
    for (adapter, load) in adapters {
        if let Some(load) = load
            && best.as_ref().is_none_or(|(_, most)| load > *most)
        {
            best = Some((adapter, load));
        }
    }
    best.map(|(adapter, _)| adapter)
}

#[cfg(test)]
mod tests;
