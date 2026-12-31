//! Installed memory and its slots.

use tt_core::perf::system::{MemoryInfo, SystemError};
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::System::SystemInformation::{
    FIRMWARE_TABLE_PROVIDER, GetPhysicallyInstalledSystemMemory, GetSystemFirmwareTable,
    GlobalMemoryStatusEx, MEMORYSTATUSEX,
};

use super::smbios::{self, Slots};
use crate::wipe::wipe;

const RSMB: FIRMWARE_TABLE_PROVIDER = FIRMWARE_TABLE_PROVIDER(u32::from_be_bytes(*b"RSMB"));

pub(super) fn read() -> Result<MemoryInfo, SystemError> {
    let total = installed();
    let slots = firmware_slots();
    if total.is_err() && slots.is_err() {
        return Err(SystemError::Malformed);
    }
    let (filled, free) = match slots {
        Ok(Slots { filled, free }) => (Ok(filled), Ok(free)),
        Err(reason) => (Err(reason), Err(reason)),
    };
    Ok(MemoryInfo {
        total,
        usable: usable(),
        slots: filled,
        free_slots: free,
    })
}

fn installed() -> Reading<u64> {
    let mut kib = 0u64;
    // SAFETY: a valid out pointer.
    unsafe { GetPhysicallyInstalledSystemMemory(&mut kib) }.map_err(|_| Unavailable::Failed)?;
    Ok(kib.saturating_mul(1024))
}

/// What is installed less what the hardware keeps for itself.
fn usable() -> Reading<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the struct carries its size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.map_err(|_| Unavailable::Failed)?;
    Ok(status.ullTotalPhys)
}

/// The raw table holds serial numbers: it is zeroed as soon as the slots are parsed.
fn firmware_slots() -> Reading<Slots> {
    // SAFETY: a size query.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    if size == 0 {
        return Err(Unavailable::Failed);
    }
    let mut raw = vec![0u8; size as usize];
    // SAFETY: the buffer is passed as a slice with its length.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut raw)) };
    let slots = raw
        .get(..written as usize)
        .filter(|table| !table.is_empty())
        .ok_or(Unavailable::Failed)
        .and_then(|table| smbios::slots(table).ok_or(Unavailable::NotReported));
    wipe(&mut raw);
    slots
}
