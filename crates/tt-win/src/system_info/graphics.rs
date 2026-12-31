//! Display adapters, from device nodes and driver keys only: no driver is opened, so a sleeping
//! GPU stays asleep. Software and virtual adapters are not listed.

use tt_core::perf::system::{GraphicsAdapter, GraphicsInfo, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_DriverDate, DEVPKEY_Device_DriverVersion,
};
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::Time::FileTimeToSystemTime;

use crate::perf::adapters;
use crate::perf::devnode::{property, text};

pub(super) fn read() -> Result<GraphicsInfo, SystemError> {
    // what Windows already holds about its displays: nothing is asked of a driver
    let displays = super::displays::by_adapter();
    let adapters = adapters::list()
        .into_iter()
        .map(|adapter| {
            let devnode = adapter.target.devnode;
            let driven = displays
                .iter()
                .filter(|(luid, _)| adapter.target.luid == Some(*luid))
                .map(|(_, name)| name.clone())
                .collect();
            GraphicsAdapter {
                displays: driven,
                name: adapter.name,
                dedicated_memory: adapter.dedicated_total,
                driver_version: property(devnode, &DEVPKEY_Device_DriverVersion)
                    .map(|b| text(&b))
                    .filter(|v| !v.is_empty())
                    .ok_or(Unavailable::NotReported),
                driver_date: date(property(devnode, &DEVPKEY_Device_DriverDate)),
            }
        })
        .collect();
    Ok(GraphicsInfo { adapters })
}

/// A `FILETIME` as `YYYY-MM-DD`.
pub(super) fn date(bytes: Option<Vec<u8>>) -> Reading<String> {
    let ticks = bytes
        .and_then(|b| b.try_into().ok())
        .map(u64::from_le_bytes)
        .filter(|&t| t > 0)
        .ok_or(Unavailable::NotReported)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut time = SYSTEMTIME::default();
    // SAFETY: valid in and out pointers.
    unsafe { FileTimeToSystemTime(&file, &mut time) }.map_err(|_| Unavailable::NotReported)?;
    Ok(format!(
        "{:04}-{:02}-{:02}",
        time.wYear, time.wMonth, time.wDay
    ))
}

#[cfg(test)]
mod tests;
