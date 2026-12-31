//! The fields read only for the process whose details are shown.

use std::ffi::c_void;

use tt_core::perf::{ProcessDetails, ProcessIdentity, Reading, Unavailable};
use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{HANDLE, STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};

use super::{ProcessError, action, open};

/// Room for the longest command line (32767 characters) and its header.
const MAX_BYTES: u32 = 1 << 17;

/// `Err(Gone)` if the PID no longer belongs to this identity. The command line may hold
/// secrets: never log it.
pub fn details(identity: ProcessIdentity) -> Result<ProcessDetails, ProcessError> {
    let process = match open::query(identity) {
        Ok(process) => process,
        Err(ProcessError::AccessDenied) => {
            return Ok(ProcessDetails {
                command_line: Err(Unavailable::Protected),
                priority: Err(Unavailable::Protected),
                efficiency_mode: Err(Unavailable::Protected),
            });
        }
        Err(error) => return Err(error),
    };
    Ok(ProcessDetails {
        command_line: command_line(process.0),
        priority: action::priority_of(process.0).map_err(|_| Unavailable::NotReported),
        efficiency_mode: action::efficiency_of(process.0).map_err(|_| Unavailable::NotReported),
    })
}

fn command_line(process: HANDLE) -> Reading<String> {
    let mut needed = 0u32;
    // SAFETY: a zero-length query only writes the needed size.
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessCommandLineInformation,
            std::ptr::null_mut(),
            0,
            &mut needed,
        )
    };
    if status != STATUS_INFO_LENGTH_MISMATCH || needed == 0 || needed > MAX_BYTES {
        return Err(Unavailable::Protected);
    }
    // `u64` elements align the UNICODE_STRING at the start.
    let mut buffer = vec![0u64; (needed as usize).div_ceil(8)];
    // SAFETY: the buffer is writable for at least `needed` bytes.
    let status = unsafe {
        NtQueryInformationProcess(
            process,
            ProcessCommandLineInformation,
            buffer.as_mut_ptr().cast::<c_void>(),
            needed,
            &mut needed,
        )
    };
    if status.is_err() || size_of_val(buffer.as_slice()) < size_of::<UNICODE_STRING>() {
        return Err(Unavailable::Protected);
    }
    // SAFETY: the buffer starts with the UNICODE_STRING the call wrote and is aligned.
    let text = unsafe { buffer.as_ptr().cast::<UNICODE_STRING>().read() };
    let length = usize::from(text.Length);
    let start = (text.Buffer.0 as usize).wrapping_sub(buffer.as_ptr() as usize);
    let inside = start.is_multiple_of(2)
        && start
            .checked_add(length)
            .is_some_and(|end| end <= size_of_val(buffer.as_slice()));
    if length == 0 {
        return Ok(String::new());
    }
    if !inside {
        return Err(Unavailable::NotReported);
    }
    // SAFETY: the characters were just checked to lie inside `buffer`.
    let units = unsafe { std::slice::from_raw_parts(text.Buffer.0, length / 2) };
    Ok(String::from_utf16_lossy(units))
}
