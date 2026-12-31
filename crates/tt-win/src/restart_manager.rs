//! Who is using a file, through Restart Manager. It only asks: nothing is ever shut down or
//! restarted, and those functions are not used anywhere.
//!
//! The path and the returned names are never logged.

use std::io::ErrorKind;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use tt_core::perf::{AppKind, FileUser, ProcessIdentity};
use windows::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RM_PROCESS_INFO, RmConsole, RmCritical, RmEndSession, RmExplorer,
    RmGetList, RmMainWindow, RmOtherWindow, RmRegisterResources, RmService, RmStartSession,
};
use windows::core::{PCWSTR, PWSTR};

/// How often the list is asked for while it grows.
const TRIES: u32 = 5;
/// Room for users that appear between the size answer and the next try.
const HEADROOM: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FileUsersError {
    #[error("folders are not supported")]
    Folder,
    #[error("the file no longer exists")]
    Missing,
    /// A Windows error code.
    #[error("restart manager error {0}")]
    Windows(u32),
}

/// A session that is ended when dropped. Windows allows 64 of them per user session.
struct Session(u32);

impl Session {
    fn start() -> Result<Self, FileUsersError> {
        let mut handle = 0;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        // SAFETY: a valid out pointer and a key buffer of the documented length.
        check(unsafe { RmStartSession(&mut handle, None, PWSTR(key.as_mut_ptr())) })?;
        Ok(Self(handle))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: the session was started by `start` and is ended once.
        let code = unsafe { RmEndSession(self.0) };
        if code != ERROR_SUCCESS {
            tracing::warn!(code = code.0, "could not end a restart manager session");
        }
    }
}

fn check(code: WIN32_ERROR) -> Result<(), FileUsersError> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(FileUsersError::Windows(code.0))
    }
}

/// The processes and services using the file at the full path `path`. Processes Windows
/// protects and some ways of holding a file are not reported. Blocks: call it from a worker.
pub fn file_users(path: &Path) -> Result<Vec<FileUser>, FileUsersError> {
    match std::fs::metadata(path) {
        Ok(found) if found.is_dir() => return Err(FileUsersError::Folder),
        Err(error) if error.kind() == ErrorKind::NotFound => return Err(FileUsersError::Missing),
        // Restart Manager may still answer for a file that cannot be looked at.
        _ => {}
    }
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let session = Session::start()?;
    let files = [PCWSTR(name.as_ptr())];
    // SAFETY: one NUL-terminated path that outlives the call.
    check(unsafe { RmRegisterResources(session.0, Some(&files), None, None) })?;
    let rows = list(|needed, count, rows| {
        let mut reasons = 0;
        // SAFETY: `rows` is null or writable for `count` entries; the other pointers are
        // valid for the call.
        unsafe { RmGetList(session.0, needed, count, rows, &mut reasons) }
    })?;
    Ok(rows.iter().map(user).collect())
}

/// Asks again while the list does not fit. `get` is `RmGetList` without the session.
fn list(
    mut get: impl FnMut(&mut u32, &mut u32, Option<*mut RM_PROCESS_INFO>) -> WIN32_ERROR,
) -> Result<Vec<RM_PROCESS_INFO>, FileUsersError> {
    let mut rows: Vec<RM_PROCESS_INFO> = Vec::new();
    for _ in 0..TRIES {
        let (mut needed, mut count) = (0, rows.len() as u32);
        let buffer = (!rows.is_empty()).then_some(rows.as_mut_ptr());
        let code = get(&mut needed, &mut count, buffer);
        if code == ERROR_MORE_DATA {
            rows = vec![RM_PROCESS_INFO::default(); (needed + HEADROOM) as usize];
            continue;
        }
        check(code)?;
        rows.truncate(count as usize);
        return Ok(rows);
    }
    Err(FileUsersError::Windows(ERROR_MORE_DATA.0))
}

fn text(units: &[u16]) -> String {
    let end = units.iter().position(|&u| u == 0).unwrap_or(units.len());
    String::from_utf16_lossy(&units[..end])
}

// the constants of the `windows` crate keep their Windows names
#[allow(non_upper_case_globals)]
fn user(row: &RM_PROCESS_INFO) -> FileUser {
    let started = row.Process.ProcessStartTime;
    FileUser {
        identity: ProcessIdentity {
            pid: row.Process.dwProcessId,
            created: u64::from(started.dwHighDateTime) << 32 | u64::from(started.dwLowDateTime),
        },
        name: text(&row.strAppName),
        kind: match row.ApplicationType {
            RmMainWindow | RmOtherWindow => AppKind::App,
            RmService => AppKind::Service(text(&row.strServiceShortName)),
            RmExplorer => AppKind::Explorer,
            RmConsole => AppKind::Console,
            RmCritical => AppKind::Critical,
            _ => AppKind::Unknown,
        },
    }
}

#[cfg(test)]
mod tests;
