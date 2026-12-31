//! Whether a path is on this machine. Network paths are never read for icons or existence.

use std::path::Path;

use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::core::PCWSTR;

use crate::handle::wide;

/// `GetDriveTypeW` results.
const DRIVE_UNKNOWN: u32 = 0;
const DRIVE_REMOTE: u32 = 4;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Location {
    Local,
    /// UNC, a mapped network drive, or anything that cannot be told to be local.
    Elsewhere,
}

pub(super) fn of(path: &Path) -> Location {
    classify(&path.to_string_lossy(), |root| {
        let root = wide(root);
        // SAFETY: the root is NUL-terminated; the call reads the drive table only.
        unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) }
    })
}

fn classify(path: &str, drive_type: impl Fn(&str) -> u32) -> Location {
    let path = path.replace('/', "\\");
    // `\\?\C:\` is a local path in its long form; every other `\\` start is not.
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let bytes = path.as_bytes();
    let has_drive =
        bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
    if !has_drive {
        return Location::Elsewhere;
    }
    match drive_type(&path[..3]) {
        DRIVE_REMOTE | DRIVE_UNKNOWN => Location::Elsewhere,
        _ => Location::Local,
    }
}
