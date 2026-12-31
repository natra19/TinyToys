//! Charge from the system power status; rate, capacity and cycles from the battery driver.

mod driver;

use tt_core::perf::{
    BatterySample, BatteryState, DeviceData, DeviceId, DeviceSample, Reading, Unavailable,
};
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

use super::Detail;

const NO_BATTERY: u8 = 128;
const UNKNOWN: u8 = 255;
const DISCHARGING: u32 = 2;
const CHARGING: u32 = 4;

/// What a battery is, as the battery driver tells it.
pub(crate) struct BatteryFacts {
    pub(crate) design_mwh: Reading<u64>,
    pub(crate) full_mwh: Reading<u64>,
    pub(crate) cycles: Reading<u32>,
    pub(crate) chemistry: Reading<String>,
}

/// Each battery that answers; empty without one.
pub(crate) fn facts() -> Vec<BatteryFacts> {
    driver::Devices::open().facts()
}

#[derive(Default)]
pub(super) struct Battery {
    driver: Option<driver::Devices>,
}

impl Battery {
    /// `None` on a PC without a battery.
    pub(super) fn sample(&mut self, detail: Detail) -> Option<DeviceSample> {
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: a valid out pointer.
        unsafe { GetSystemPowerStatus(&mut status) }.ok()?;
        if status.BatteryFlag != UNKNOWN && status.BatteryFlag & NO_BATTERY != 0 {
            self.driver = None;
            return None;
        }
        let online = status.ACLineStatus == 1;
        let charging = status.BatteryFlag != UNKNOWN && status.BatteryFlag & 8 != 0;
        let flags = if charging {
            CHARGING
        } else if status.ACLineStatus == 0 {
            DISCHARGING
        } else {
            0
        };
        let mut sample = BatterySample {
            charge_percent: (status.BatteryLifePercent <= 100)
                .then(|| f32::from(status.BatteryLifePercent))
                .ok_or(Unavailable::NotReported),
            state: state(Err(Unavailable::NotReported), flags, online),
            rate_watts: Err(Unavailable::NotReported),
            design_mwh: Err(Unavailable::NotReported),
            full_mwh: Err(Unavailable::NotReported),
            cycles: Err(Unavailable::NotReported),
        };
        if detail == Detail::Full {
            self.add_details(&mut sample, online);
        }
        Some(DeviceSample {
            id: DeviceId::Battery,
            name: "Battery".to_owned(),
            data: DeviceData::Battery(sample),
        })
    }

    /// What only the battery driver knows.
    fn add_details(&mut self, sample: &mut BatterySample, online: bool) {
        let devices = self.driver.get_or_insert_with(driver::Devices::open);
        let Some(read) = devices.read() else {
            // A battery may have been swapped: look for it again next time.
            self.driver = None;
            return;
        };
        sample.state = state(read.rate_mw, read.flags, online);
        sample.rate_watts = read.rate_mw.and_then(|mw| {
            (mw != 0)
                .then(|| mw.unsigned_abs() as f32 / 1000.0)
                .ok_or(Unavailable::NotReported)
        });
        sample.design_mwh = read.design_mwh;
        sample.full_mwh = read.full_mwh;
        sample.cycles = read.cycles;
    }
}

/// The sign of the rate decides; the flags can say discharging while plugged in at rate 0.
fn state(rate_mw: Reading<i64>, flags: u32, online: bool) -> Reading<BatteryState> {
    match rate_mw {
        Ok(rate) if rate > 0 => Ok(BatteryState::Charging),
        Ok(rate) if rate < 0 => Ok(BatteryState::Discharging),
        Ok(_) if online => Ok(BatteryState::Idle),
        _ if flags & CHARGING != 0 => Ok(BatteryState::Charging),
        _ if online => Ok(BatteryState::Idle),
        _ if flags & DISCHARGING != 0 => Ok(BatteryState::Discharging),
        _ => Err(Unavailable::NotReported),
    }
}

#[cfg(test)]
mod tests;
