//! Moving finished files into place without a moment where the content is half written.

use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use windows::Win32::Storage::FileSystem::{
    MOVEFILE_WRITE_THROUGH, MoveFileExW, REPLACEFILE_IGNORE_ACL_ERRORS,
    REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
};
use windows::core::PCWSTR;

fn wide_path(path: &Path) -> io::Result<Vec<u16>> {
    let mut units: Vec<u16> = path.as_os_str().encode_wide().collect();
    if units.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    units.push(0);
    Ok(units)
}

/// Keeps the Win32 code, so that callers can tell a full disk from a locked file.
fn io_error(error: windows::core::Error) -> io::Error {
    let code = error.code().0 as u32;
    if code >> 16 == 0x8007 {
        io::Error::from_raw_os_error((code & 0xFFFF) as i32)
    } else {
        io::Error::other(error)
    }
}

/// Renames within a volume and fails if `to` already exists.
pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (wide_path(from)?, wide_path(to)?);
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe {
        MoveFileExW(
            PCWSTR(from.as_ptr()),
            PCWSTR(to.as_ptr()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(io_error)
}

/// `ReplaceFileW`: `target` gets the content of `replacement`, its old content becomes `backup`.
/// All three must be on one volume and `target` must exist.
///
/// On failure, or if the process dies inside the call, `target` may be missing while
/// `replacement` and `backup` exist; the caller has to recover from that.
pub fn replace_file(target: &Path, replacement: &Path, backup: &Path) -> io::Result<()> {
    let (target, replacement, backup) = (
        wide_path(target)?,
        wide_path(replacement)?,
        wide_path(backup)?,
    );
    // SAFETY: the three strings are NUL-terminated and outlive the call; the reserved
    // pointers are null.
    unsafe {
        ReplaceFileW(
            PCWSTR(target.as_ptr()),
            PCWSTR(replacement.as_ptr()),
            PCWSTR(backup.as_ptr()),
            REPLACEFILE_IGNORE_MERGE_ERRORS | REPLACEFILE_IGNORE_ACL_ERRORS,
            None,
            None,
        )
    }
    .map_err(io_error)
}

/// What [`write`] may do with a file that is already at the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// Fail with `AlreadyExists`.
    Keep,
    /// The user confirmed that this file is replaced.
    Replace,
}

/// Writes a temporary file beside `target`, flushes it and moves it into place. On failure the
/// target is as it was and the temporary file is removed. A read-only target is not replaced.
pub fn write(target: &Path, bytes: &[u8], existing: Existing) -> io::Result<()> {
    let folder = target
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .ok_or(io::ErrorKind::InvalidInput)?;
    // removed on drop, also when persisting fails
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    match existing {
        Existing::Keep => file
            .persist_noclobber(target)
            .map(drop)
            .map_err(|error| error.error),
        Existing::Replace => tt_core::replace::replace(file, target),
    }
}

#[cfg(test)]
mod tests;
