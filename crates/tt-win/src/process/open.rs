//! Opening a process and checking that it is the one meant.

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, HANDLE};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_ACCESS_RIGHTS, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{ProcessError, ProcessIdentity};
use crate::handle::OwnedHandle;

pub(super) fn open_with(
    pid: u32,
    rights: PROCESS_ACCESS_RIGHTS,
) -> Result<OwnedHandle, ProcessError> {
    // SAFETY: no preconditions; the handle is owned by the result.
    match unsafe { OpenProcess(rights, false, pid) } {
        Ok(handle) => Ok(OwnedHandle(handle)),
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            Err(ProcessError::AccessDenied)
        }
        // No process has this PID.
        Err(error) if error.code() == ERROR_INVALID_PARAMETER.to_hresult() => {
            Err(ProcessError::Gone)
        }
        Err(error) => Err(error.into()),
    }
}

pub(super) fn check_identity(
    process: HANDLE,
    identity: ProcessIdentity,
) -> Result<(), ProcessError> {
    match crate::focus::creation_time(process) {
        Some(created) if created == identity.created => Ok(()),
        _ => Err(ProcessError::Gone),
    }
}

/// A handle for reading, on exactly this process.
pub(super) fn query(identity: ProcessIdentity) -> Result<OwnedHandle, ProcessError> {
    let process = open_with(identity.pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
    check_identity(process.0, identity)?;
    Ok(process)
}
