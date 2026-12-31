//! Why a recording ends, and the rules that end it.

use std::time::Duration;

/// A recording does not start with less free space than this.
pub const MIN_FREE_TO_START: u64 = 500 * 1024 * 1024;
/// A running recording is finished below this.
pub const MIN_FREE: u64 = 200 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    /// `Stop`, the hotkey or the tray.
    User,
    /// The recording is thrown away.
    Discard,
    Locked,
    Slept,
    DisplayChanged,
    DiskFull,
    /// The drive refuses a file this large (FAT32).
    FileTooLarge,
    TimeLimit,
    SizeLimit,
    /// Module off, quit or the end of the Windows session.
    Quit,
    /// The encoder, the graphics device or the capture was lost.
    Failed,
}

/// Limits of one recording beside the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Limits {
    pub duration: Option<Duration>,
    pub bytes: Option<u64>,
}

pub fn can_start(free: u64) -> bool {
    free >= MIN_FREE_TO_START
}

/// Whether a running recording has to end. `free` is `None` when it could not be read.
pub fn check(
    limits: Limits,
    elapsed: Duration,
    bytes: u64,
    free: Option<u64>,
) -> Option<StopReason> {
    if free.is_some_and(|free| free < MIN_FREE) {
        Some(StopReason::DiskFull)
    } else if limits.duration.is_some_and(|max| elapsed >= max) {
        Some(StopReason::TimeLimit)
    } else if limits.bytes.is_some_and(|max| bytes >= max) {
        Some(StopReason::SizeLimit)
    } else {
        None
    }
}

/// The reason behind a failed write, from its `HRESULT`.
pub fn write_failure(code: i32) -> StopReason {
    match code as u32 {
        // ERROR_DISK_FULL, ERROR_HANDLE_DISK_FULL, STG_E_MEDIUMFULL
        0x8007_0070 | 0x8007_0027 | 0x8003_0070 => StopReason::DiskFull,
        // ERROR_FILE_TOO_LARGE
        0x8007_00DF => StopReason::FileTooLarge,
        _ => StopReason::Failed,
    }
}
