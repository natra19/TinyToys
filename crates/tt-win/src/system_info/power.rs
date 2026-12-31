//! Batteries from the battery driver; fans from the ASUS driver and, for a GPU that is
//! awake and in use, the NVIDIA driver.

use tt_core::perf::system::{
    BatteryCapacity, BatteryInfo, BatteryPower, CoolingInfo, Fan, FanKind, FanSpeed, SystemError,
};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use crate::perf::{BatteryFacts, asus_fans, battery_facts, gpu_fans};

/// Empty on a PC without a battery.
pub(super) fn battery() -> Result<BatteryInfo, SystemError> {
    let batteries = battery_facts().into_iter().map(capacity).collect();
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: a valid out pointer.
    let known = unsafe { GetSystemPowerStatus(&mut status) }.is_ok();
    let charge_percent = (known && status.BatteryLifePercent <= 100)
        .then(|| f32::from(status.BatteryLifePercent))
        .ok_or(Unavailable::NotReported);
    Ok(BatteryInfo {
        batteries,
        charge_percent,
        power: known
            .then(|| power(status.ACLineStatus, status.BatteryFlag))
            .flatten()
            .ok_or(Unavailable::NotReported),
    })
}

/// From the line status and the flags of `SYSTEM_POWER_STATUS`.
fn power(line: u8, flags: u8) -> Option<BatteryPower> {
    const CHARGING: u8 = 8;
    const UNKNOWN: u8 = 255;
    if flags != UNKNOWN && flags & CHARGING != 0 {
        return Some(BatteryPower::Charging);
    }
    match line {
        0 => Some(BatteryPower::OnBattery),
        1 => Some(BatteryPower::PluggedIn),
        _ => None,
    }
}

fn capacity(facts: BatteryFacts) -> BatteryCapacity {
    let (design_mwh, full_mwh) = (facts.design_mwh, facts.full_mwh);
    let wear_percent = design_mwh.and_then(|design| {
        let full = full_mwh?;
        // A new battery can hold more than its design.
        (design != 0)
            .then(|| (design.saturating_sub(full) as f64 * 100.0 / design as f64) as f32)
            .ok_or(Unavailable::NotReported)
    });
    BatteryCapacity {
        design_mwh,
        full_mwh,
        wear_percent,
        cycles: facts.cycles,
        chemistry: facts.chemistry,
    }
}

pub(super) fn cooling() -> Result<CoolingInfo, SystemError> {
    Ok(CoolingInfo {
        fans: fans(asus_fans(), gpu_fans),
    })
}

/// The GPU driver is asked only if ASUS has no GPU fan speed.
fn fans(
    asus: Option<(Reading<u32>, Reading<u32>)>,
    gpu: impl FnOnce() -> Vec<Reading<f32>>,
) -> Vec<Fan> {
    let mut out = Vec::new();
    let mut push = |kind, speed: Reading<FanSpeed>| {
        // A sensor that is not there is not a fan.
        if speed != Err(Unavailable::NotReported) {
            out.push(Fan { kind, speed });
        }
    };
    let (cpu, asus_gpu) = asus.map_or((None, None), |(c, g)| (Some(c), Some(g)));
    if let Some(cpu) = cpu {
        push(FanKind::Cpu, cpu.map(FanSpeed::Rpm));
    }
    match asus_gpu {
        Some(Ok(rpm)) => push(FanKind::Gpu, Ok(FanSpeed::Rpm(rpm))),
        _ => {
            for percent in gpu() {
                push(FanKind::Gpu, percent.map(|p| FanSpeed::Percent(p as u32)));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
