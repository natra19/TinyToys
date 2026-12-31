//! Where this process and Windows are, asked of Windows and not of the environment.

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows::Win32::System::SystemInformation::GetSystemWindowsDirectoryW;
use windows::Win32::System::Threading::GetCurrentProcess;

/// The executable of this process, in the form the facts of other processes give theirs.
pub fn own_image_path() -> Option<PathBuf> {
    // SAFETY: the pseudo handle needs no closing.
    super::facts::image_path(unsafe { GetCurrentProcess() }).ok()
}

/// `%SystemRoot%` as the system knows it.
pub fn windows_directory() -> Option<PathBuf> {
    let mut buffer = [0u16; 260];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetSystemWindowsDirectoryW(Some(&mut buffer)) } as usize;
    (length > 0 && length < buffer.len())
        .then(|| PathBuf::from(OsString::from_wide(&buffer[..length])))
}
