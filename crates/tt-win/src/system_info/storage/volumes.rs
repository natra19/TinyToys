//! The volumes with a drive letter: which disk each starts on, its file system and its space.
//! The volume label, which the user can change, is never asked for.

use tt_core::perf::system::Volume;
use tt_core::perf::{Reading, Unavailable};
use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SetThreadErrorMode, THREAD_ERROR_MODE,
};
use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::core::PCWSTR;

use crate::handle::wide;
use crate::perf::ioctl;

/// `CTL_CODE('V', 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`; not in the metadata.
const IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS: u32 = 0x0056_0000;
const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;
/// `VOLUME_DISK_EXTENTS` with its one extent.
const EXTENTS: usize = 32;

/// Each letter of a local disk and the disk number it starts on. The volume manager answers,
/// so no disk is woken. A volume over several disks is left out.
pub(super) fn letters() -> Vec<(char, u32)> {
    // a drive without a medium must fail, not ask the user for one
    let mut before = THREAD_ERROR_MODE::default();
    // SAFETY: a valid out pointer; restored below.
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut before)) };
    // SAFETY: no arguments.
    let present = unsafe { GetLogicalDrives() };
    let found = (0..26u8)
        .filter(|bit| present & (1 << bit) != 0)
        .map(|bit| char::from(b'A' + bit))
        .filter_map(|letter| Some((letter, disk_of(letter)?)))
        .collect();
    // SAFETY: the mode that was there.
    let _ = unsafe { SetThreadErrorMode(before, None) };
    found
}

fn disk_of(letter: char) -> Option<u32> {
    let root = wide(&format!(r"{letter}:\"));
    // SAFETY: a NUL-terminated root path.
    let kind = unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) };
    if kind != FIXED && kind != REMOVABLE {
        return None;
    }
    let device = ioctl::open(&wide(&format!(r"\\.\{letter}:")), 0).ok()?;
    let mut reply = [0u8; EXTENTS];
    let written = ioctl::control(
        &device,
        IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
        &[],
        &mut reply,
    )
    .ok()?;
    let reply = &reply[..written];
    (ioctl::u32_at(reply, 0)? == 1)
        .then(|| ioctl::u32_at(reply, 8))
        .flatten()
}

/// The file system and the space are asked only of an awake disk.
pub(super) fn volume(letter: char, awake: bool) -> Volume {
    let asked = if awake {
        (space(letter), file_system(letter))
    } else {
        (Err(Unavailable::NotReported), Err(Unavailable::NotReported))
    };
    let (space, file_system) = asked;
    Volume {
        letter,
        system: system_letter() == Some(letter),
        file_system,
        total: space.map(|s| s.0),
        free: space.map(|s| s.1),
    }
}

fn space(letter: char) -> Reading<(u64, u64)> {
    let root = wide(&format!(r"{letter}:\"));
    let (mut total, mut free) = (0u64, 0u64);
    // SAFETY: a NUL-terminated root path and valid out pointers.
    unsafe {
        GetDiskFreeSpaceExW(
            PCWSTR(root.as_ptr()),
            None,
            Some(&mut total),
            Some(&mut free),
        )
    }
    .map_err(|_| Unavailable::Failed)?;
    Ok((total, free))
}

fn file_system(letter: char) -> Reading<String> {
    let root = wide(&format!(r"{letter}:\"));
    let mut name = [0u16; 32];
    // SAFETY: a NUL-terminated root path; the buffer is passed as a slice with its length.
    unsafe {
        GetVolumeInformationW(
            PCWSTR(root.as_ptr()),
            None,
            None,
            None,
            None,
            Some(&mut name),
        )
    }
    .map_err(|_| Unavailable::Failed)?;
    let end = name.iter().position(|&u| u == 0).unwrap_or(name.len());
    (end > 0)
        .then(|| String::from_utf16_lossy(&name[..end]))
        .ok_or(Unavailable::NotReported)
}

/// The drive letter of the Windows folder.
fn system_letter() -> Option<char> {
    let mut path = [0u16; 260];
    // SAFETY: the buffer is passed as a slice with its length.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut path)) };
    let first = path.first().filter(|_| length > 0)?;
    char::from_u32(u32::from(*first)).map(|c| c.to_ascii_uppercase())
}
