//! Processor load, clock, package power, temperature, fans and system counts.

use std::sync::OnceLock;
use std::time::Duration;

use tt_core::perf::{
    AsusFans, CpuSample, CpuTemperature, DeviceData, DeviceId, DeviceSample, Reading, ThermalZone,
    Unavailable,
};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::w;

use super::asus::{Asus, Sensor};
use super::pdh::{Items, Query};
use super::slot::Slot;

const UTILITY: usize = 0;
const PERFORMANCE: usize = 1;
const FREQUENCY: usize = 2;
const LOAD_PATHS: [&str; 3] = [
    r"\Processor Information(*)\% Processor Utility",
    r"\Processor Information(_Total)\% Processor Performance",
    r"\Processor Information(_Total)\Processor Frequency",
];
const POWER_PATHS: [&str; 1] = [r"\Energy Meter(*)\Power"];
const THERMAL_PATHS: [&str; 1] = [r"\Thermal Zone Information(*)\Temperature"];
const KELVIN: f64 = 273.15;

/// What is read besides load and clock.
#[derive(Clone, Copy)]
pub(super) struct Extras {
    pub(super) power: bool,
    /// Temperature and fans.
    pub(super) heat: bool,
    /// The user allows the firmware thermal zones.
    pub(super) zones: bool,
}

#[derive(Default)]
pub(super) struct Cpu {
    load: Slot<Query>,
    power: Slot<Query>,
    thermal: Slot<Query>,
    /// `Some(None)`: looked for and not there.
    asus: Option<Option<Asus>>,
}

impl Cpu {
    fn load(&mut self) -> Reading<&mut Query> {
        let query = self
            .load
            .get_or_open("cpu counters", || Query::open(&LOAD_PATHS))?;
        query.collect();
        Ok(query)
    }

    pub(super) fn total(&mut self) -> Reading<f32> {
        percent(self.load()?.value(UTILITY, "_Total")?)
    }

    pub(super) fn close_unused(&mut self, used: Extras) {
        if !used.power {
            self.power = Slot::Closed;
        }
        if !used.heat {
            self.asus = None;
        }
        if !used.heat || !used.zones {
            self.thermal = Slot::Closed;
        }
    }

    pub(super) fn retry(&mut self) {
        self.load.retry();
        self.power.retry();
        self.thermal.retry();
    }

    pub(super) fn sample(&mut self, extras: Extras) -> DeviceSample {
        let total = self.total();
        let (per_core, clock_mhz) = match self.load() {
            Ok(query) => (
                query.items(UTILITY).and_then(per_core),
                clock(
                    query.value(FREQUENCY, "_Total"),
                    query.value(PERFORMANCE, "_Total"),
                ),
            ),
            Err(reason) => (Err(reason), Err(reason)),
        };
        let counts = counts();
        let mut sample = CpuSample {
            model: model(),
            total,
            per_core,
            clock_mhz,
            power_watts: Err(Unavailable::NotReported),
            temperature: Err(Unavailable::NotReported),
            fans: None,
            processes: counts.map(|c| c.0),
            threads: counts.map(|c| c.1),
            uptime: Ok(uptime()),
        };
        if extras.power {
            sample.power_watts = self.package_power();
        }
        if extras.heat {
            (sample.temperature, sample.fans) = self.heat(extras.zones);
        }
        DeviceSample {
            id: DeviceId::Cpu,
            name: "CPU".to_owned(),
            data: DeviceData::Cpu(sample),
        }
    }

    fn package_power(&mut self) -> Reading<f32> {
        let query = self
            .power
            .get_or_open("energy meter", || Query::open(&POWER_PATHS));
        // A PC without the counter set has no meter; that is not a failure to retry.
        let Ok(query) = query else {
            return Err(Unavailable::NoPowerMeter);
        };
        query.collect();
        match query.items(0) {
            Ok(items) => package_watts(items),
            Err(Unavailable::NotReported) => Err(Unavailable::NoPowerMeter),
            Err(reason) => Err(reason),
        }
    }

    fn heat(&mut self, zones_allowed: bool) -> (Reading<CpuTemperature>, Option<AsusFans>) {
        if let Some(asus) = self.asus.get_or_insert_with(Asus::open) {
            let temperature = asus
                .read(Sensor::CpuTemperature)
                .map(|c| CpuTemperature::Asus(c as f32));
            let fans = AsusFans {
                cpu_rpm: asus.read(Sensor::CpuFan),
                gpu_rpm: asus.read(Sensor::GpuFan),
            };
            return (temperature, Some(fans));
        }
        let query = zone_source(&mut self.thermal, zones_allowed, || {
            Query::open(&THERMAL_PATHS)
        });
        let zones = query.and_then(|query| {
            query.collect();
            query.items(0).and_then(thermal_zones)
        });
        (zones.map(CpuTemperature::ThermalZones), None)
    }
}

/// The thermal zone source, which is neither opened nor kept while the user has it off:
/// reading it is reported to make some laptops slow the processor until a restart.
fn zone_source<T>(
    slot: &mut Slot<T>,
    allowed: bool,
    open: impl FnOnce() -> Result<T, u32>,
) -> Reading<&mut T> {
    if !allowed {
        *slot = Slot::Closed;
        return Err(Unavailable::ThermalZonesOff);
    }
    slot.get_or_open("thermal zones", open)
}

/// `ProcessorNameString` of the first processor, read once.
fn model() -> Reading<String> {
    static MODEL: OnceLock<Option<String>> = OnceLock::new();
    MODEL
        .get_or_init(read_model)
        .clone()
        .ok_or(Unavailable::NotReported)
}

fn read_model() -> Option<String> {
    let mut units = [0u16; 128];
    let mut size = size_of_val(&units) as u32;
    // SAFETY: NUL-terminated names; the buffer is passed with its size in bytes.
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
            RRF_RT_REG_SZ,
            None,
            Some(units.as_mut_ptr().cast()),
            Some(&mut size),
        )
    }
    .ok()
    .ok()?;
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    let name = String::from_utf16_lossy(&units[..end]).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

fn percent(value: f64) -> Reading<f32> {
    Ok(value.clamp(0.0, 100.0) as f32)
}

/// `group,index` of one logical processor; totals give `None`.
fn processor(instance: &str) -> Option<(u32, u32)> {
    let (group, index) = instance.split_once(',')?;
    Some((group.parse().ok()?, index.parse().ok()?))
}

/// In group and number order. All or nothing: a gap would shift the later graphs.
fn per_core(items: &Items) -> Reading<Vec<f32>> {
    let mut cores: Vec<_> = items
        .iter()
        .filter_map(|(name, value)| Some((processor(name)?, *value)))
        .collect();
    cores.sort_by_key(|&(at, _)| at);
    if cores.is_empty() {
        return Err(Unavailable::NotReported);
    }
    cores
        .into_iter()
        .map(|(_, value)| percent(value.ok_or(Unavailable::NotReported)?))
        .collect()
}

fn clock(base_mhz: Reading<f64>, performance: Reading<f64>) -> Reading<u32> {
    let mhz = base_mhz? * performance? / 100.0;
    if mhz >= 1.0 {
        Ok(mhz.round() as u32)
    } else {
        Err(Unavailable::NotReported)
    }
}

/// The sum of the RAPL package domains, which the meter reports in milliwatts.
fn package_watts(items: &Items) -> Reading<f32> {
    let packages = items
        .iter()
        .filter(|(name, _)| name.to_ascii_uppercase().ends_with("_PKG"));
    let milliwatts: f64 = packages.filter_map(|&(_, value)| value).sum();
    if milliwatts > 0.0 {
        Ok((milliwatts / 1000.0) as f32)
    } else {
        Err(Unavailable::NoPowerMeter)
    }
}

fn thermal_zones(items: &Items) -> Reading<Vec<ThermalZone>> {
    let zones: Vec<_> = items
        .iter()
        .filter_map(|(name, kelvin)| {
            let celsius = (*kelvin)? - KELVIN;
            (celsius > 0.0 && celsius < 150.0).then(|| ThermalZone {
                name: name.clone(),
                celsius: celsius as f32,
            })
        })
        .collect();
    if zones.is_empty() {
        Err(Unavailable::NotReported)
    } else {
        Ok(zones)
    }
}

/// Processes and threads of the system.
fn counts() -> Reading<(u32, u32)> {
    let mut info = PERFORMANCE_INFORMATION::default();
    // SAFETY: the struct is passed with its size.
    unsafe { GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
        .map_err(|_| Unavailable::Failed)?;
    Ok((info.ProcessCount, info.ThreadCount))
}

fn uptime() -> Duration {
    Duration::from_millis(crate::clock::since_boot_ms())
}

#[cfg(test)]
mod tests;
