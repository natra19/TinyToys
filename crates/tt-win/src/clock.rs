//! Local date and time, and the time since the system started.

use std::time::{SystemTime, UNIX_EPOCH};

use tt_core::convert::LocalTime;
use windows::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// 100 ns ticks between 1601-01-01 and the Unix epoch.
const UNIX_EPOCH_TICKS: u64 = 116_444_736_000_000_000;

/// Milliseconds since the system started, the time asleep or hibernating included.
pub fn since_boot_ms() -> u64 {
    // SAFETY: no preconditions.
    unsafe { GetTickCount64() }
}

/// `time` in the current time zone; `None` for a time Windows cannot express.
pub fn local_time(time: SystemTime) -> Option<LocalTime> {
    let since = time.duration_since(UNIX_EPOCH).ok()?;
    let ticks = u64::try_from(since.as_nanos() / 100)
        .ok()?
        .checked_add(UNIX_EPOCH_TICKS)?;
    let file = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let mut utc = SYSTEMTIME::default();
    let mut local = SYSTEMTIME::default();
    // SAFETY: valid pointers to locals; `None` means the current time zone.
    unsafe {
        FileTimeToSystemTime(&file, &mut utc).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &utc, &mut local).ok()?;
    }
    Some(LocalTime {
        year: local.wYear,
        month: local.wMonth as u8,
        day: local.wDay as u8,
        hour: local.wHour as u8,
        minute: local.wMinute as u8,
        second: local.wSecond as u8,
    })
}

#[cfg(test)]
mod tests;
