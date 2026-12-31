//! GPUs: load and memory from PDH, the rest from the vendor, but only from a GPU that is
//! awake and in use (see [`policy`]). DXGI is not used.

pub(crate) mod adapters;
mod d3dkmt;
mod display;
mod engines;
mod nvml;
mod policy;
mod vendor;

use std::collections::HashMap;
use std::time::{Duration, Instant};

use tt_core::perf::{
    Demand, DeviceData, DeviceId, DeviceSample, GpuEngines, GpuSample, Reading, Unavailable,
    busiest_adapter,
};

use self::adapters::Adapter;
use self::policy::{Access, Activity, Values};
use super::pdh::Query;
use super::slot::Slot;
use super::wanted;

const ENGINES: usize = 0;
const MEMORY: usize = 1;
const PATHS: [&str; 2] = [
    r"\GPU Engine(*)\Utilization Percentage",
    r"\GPU Adapter Memory(*)\Dedicated Usage",
];
/// How often the adapter list is read again; power states are read every sample.
const REFRESH: Duration = Duration::from_secs(5);

/// The fan speed (percent) of each NVIDIA GPU, under the same policy as the sampler. Without
/// load history only a GPU that drives a display is queried.
pub(crate) fn fans() -> Vec<Reading<f32>> {
    let targets: Vec<_> = adapters::list().iter().map(|a| a.target).collect();
    let mut vendor = vendor::Drivers::default();
    let activity = Activity::default();
    let mut out = Vec::new();
    for (index, chosen) in targets.iter().enumerate().filter(|(_, t)| t.nvidia) {
        let mut polled = policy::poll(
            &targets,
            &[chosen.id()],
            &mut adapters::DevNodes,
            &mut display::driving,
            &activity,
            Instant::now(),
            &mut vendor,
        );
        out.push(polled.swap_remove(index).1.fan_percent);
    }
    out
}

#[derive(Default)]
pub(super) struct Gpu {
    query: Slot<Query>,
    adapters: Vec<Adapter>,
    listed_at: Option<Instant>,
    activity: Activity,
    vendor: vendor::Drivers,
}

impl Gpu {
    pub(super) fn retry(&mut self) {
        self.query.retry();
        self.vendor.retry();
    }

    /// Shuts NVML down.
    pub(super) fn release_vendor(&mut self) {
        self.vendor = vendor::Drivers::default();
    }

    /// With two readers, a poll that asks no driver must not unload what the other uses.
    pub(super) fn hold_vendor(&mut self, demand: &Demand) {
        self.vendor.held =
            demand.parts.gpu_sensors || matches!(demand.device_details, Some(DeviceId::Gpu(_)));
    }

    /// [`busiest_adapter`] among those not asleep. Its values are the ones a reader of
    /// "the GPU" shows.
    fn busiest(&self) -> Option<u64> {
        let Slot::Open(query) = &self.query else {
            return None;
        };
        let items = query.items(ENGINES).ok()?;
        let mut loads = Vec::new();
        for adapter in &self.adapters {
            let Some(luid) = adapter.target.luid else {
                continue;
            };
            // the same adapters as a reader of the samples sees awake
            if policy::PowerSource::in_d0(&mut adapters::DevNodes, adapter.target.devnode)
                != Some(false)
            {
                loads.push((luid, engines::busiest(items, luid)));
            }
        }
        busiest_adapter(loads.into_iter())
    }

    /// The counters with a fresh sample, after noting which adapters are under load.
    fn counters(&mut self) -> Reading<&Query> {
        let query = self
            .query
            .get_or_open("gpu counters", || Query::open(&PATHS))?;
        query.collect();
        if let Ok(items) = query.items(ENGINES) {
            self.activity.note(&engines::loaded(items), Instant::now());
        }
        Ok(query)
    }

    pub(super) fn processes(&mut self) -> Reading<HashMap<u32, GpuEngines>> {
        self.counters()?.items(ENGINES).map(engines::per_process)
    }

    pub(super) fn sample(&mut self, demand: &Demand, out: &mut Vec<DeviceSample>) {
        if self.listed_at.is_none_or(|at| at.elapsed() >= REFRESH) {
            self.listed_at = Some(Instant::now());
            self.adapters = adapters::list();
        }
        // Load first: the decision to query a vendor uses it.
        let _ = self.counters();
        let mut asked = Vec::new();
        if let Some(DeviceId::Gpu(id)) = demand.device_details {
            asked.push(id);
        }
        if demand.parts.gpu_sensors {
            asked.extend(self.busiest());
        }
        let polled = policy::poll(
            &self.adapters.iter().map(|a| a.target).collect::<Vec<_>>(),
            &asked,
            &mut adapters::DevNodes,
            &mut display::driving,
            &self.activity,
            Instant::now(),
            &mut self.vendor,
        );
        let query = match &self.query {
            Slot::Open(query) => Ok(query),
            Slot::Closed | Slot::Failed => Err(Unavailable::Failed),
        };
        for (adapter, (access, values)) in self.adapters.iter().zip(polled) {
            let id = DeviceId::Gpu(adapter.target.id());
            if wanted(demand, id).is_none() {
                continue;
            }
            out.push(DeviceSample {
                id,
                name: adapter.name.clone(),
                data: DeviceData::Gpu(sample(adapter, access, values, query)),
            });
        }
    }
}

fn sample(adapter: &Adapter, access: Access, values: Values, query: Reading<&Query>) -> GpuSample {
    if access == Access::Asleep {
        return asleep();
    }
    let luid = adapter.target.luid.ok_or(Unavailable::NotReported);
    let counter = |index, read: fn(&super::pdh::Items, u64) -> Option<f64>| {
        let luid = luid?;
        read(query?.items(index)?, luid).ok_or(Unavailable::NotReported)
    };
    GpuSample {
        utilization: counter(ENGINES, engines::busiest).map(|v| v as f32),
        dedicated_used: counter(MEMORY, engines::memory).map(|v| v as u64),
        dedicated_total: adapter.dedicated_total,
        temperature: values.temperature,
        power_watts: values.power_watts,
        clock_mhz: values.clock_mhz,
        fan_percent: values.fan_percent,
    }
}

fn asleep() -> GpuSample {
    let reason = Unavailable::Asleep;
    GpuSample {
        utilization: Err(reason),
        dedicated_used: Err(reason),
        dedicated_total: Err(reason),
        temperature: Err(reason),
        power_watts: Err(reason),
        clock_mhz: Err(reason),
        fan_percent: Err(reason),
    }
}
