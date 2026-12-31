//! What the chosen metrics need from the sampler.

use std::time::Duration;

use tt_core::perf::{Demand, Parts};

use super::metrics::Metric;

/// The overlay has its own interval, whatever the window's is.
pub const INTERVAL: Duration = Duration::from_secs(1);

/// Only the sources of these metrics. Never processes, summaries or details.
pub fn demand_for(metrics: &[Metric], firmware_zones: bool) -> Demand {
    let mut parts = Parts::default();
    for metric in metrics {
        match metric {
            // from the frame capture, not the sampler
            Metric::Fps | Metric::FrameTime | Metric::Low1 => {}
            Metric::Cpu => parts.cpu = true,
            Metric::CpuTemp => parts.cpu_heat = true,
            Metric::CpuPower => parts.cpu_power = true,
            Metric::Ram => parts.memory = true,
            Metric::Gpu | Metric::Vram => parts.gpu = true,
            Metric::GpuTemp | Metric::GpuPower => {
                parts.gpu = true;
                parts.gpu_sensors = true;
            }
            Metric::Net => parts.network = true,
            // an ASUS PC's fans, else the GPU's
            Metric::Fan => {
                parts.cpu_heat = true;
                parts.gpu = true;
                parts.gpu_sensors = true;
            }
            Metric::Battery => parts.battery = true,
        }
    }
    Demand {
        parts,
        firmware_zones: firmware_zones && metrics.contains(&Metric::CpuTemp),
        ..Demand::default()
    }
}

#[cfg(test)]
mod tests;
