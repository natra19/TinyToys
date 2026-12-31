//! Physical and committed memory.

use tt_core::perf::{DeviceData, DeviceId, DeviceSample, MemorySample, Reading, Unavailable};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// Total and available bytes.
fn physical() -> Reading<(u64, u64)> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: the struct carries its size.
    unsafe { GlobalMemoryStatusEx(&mut status) }.map_err(|_| Unavailable::Failed)?;
    Ok((status.ullTotalPhys, status.ullAvailPhys))
}

/// Used and total physical bytes, of one reading.
pub(super) fn used_and_total() -> (Reading<u64>, Reading<u64>) {
    let physical = physical();
    (
        physical.map(|(total, available)| total.saturating_sub(available)),
        physical.map(|p| p.0),
    )
}

/// Committed, commit limit and system cache in bytes.
fn commit() -> Reading<(u64, u64, u64)> {
    let mut info = PERFORMANCE_INFORMATION::default();
    // SAFETY: the struct is passed with its size.
    unsafe { GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) }
        .map_err(|_| Unavailable::Failed)?;
    let bytes = |pages: usize| (pages as u64).saturating_mul(info.PageSize as u64);
    Ok((
        bytes(info.CommitTotal),
        bytes(info.CommitLimit),
        bytes(info.SystemCache),
    ))
}

pub(super) fn sample() -> DeviceSample {
    let physical = physical();
    let commit = commit();
    DeviceSample {
        id: DeviceId::Memory,
        name: "Memory".to_owned(),
        data: DeviceData::Memory(MemorySample {
            used: physical.map(|(total, available)| total.saturating_sub(available)),
            total: physical.map(|p| p.0),
            available: physical.map(|p| p.1),
            committed: commit.map(|c| c.0),
            commit_limit: commit.map(|c| c.1),
            cached: commit.map(|c| c.2),
        }),
    }
}
