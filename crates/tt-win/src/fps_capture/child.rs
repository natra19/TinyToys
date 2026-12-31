//! Starts a process inside a kill-on-close job before it runs any code.

use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};

use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

use crate::handle::OwnedHandle;

/// Closing it ends every process in the job.
pub(super) struct Job(OwnedHandle);

// SAFETY: a job handle may be used and closed from any thread.
unsafe impl Send for Job {}

fn kill_on_close_job() -> windows::core::Result<Job> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: the info struct matches the class and size passed; the new handle is owned.
    unsafe {
        let job = OwnedHandle(CreateJobObjectW(None, None)?);
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        Ok(Job(job))
    }
}

/// Resumes the only thread of a process created suspended; an error if there is none.
fn resume(pid: u32) -> windows::core::Result<()> {
    // SAFETY: the snapshot and thread handles are owned; the entry has its size set.
    unsafe {
        let snapshot = OwnedHandle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(snapshot.0, &mut entry).is_ok();
        let mut resumed = false;
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = OwnedHandle(OpenThread(
                    THREAD_SUSPEND_RESUME,
                    false,
                    entry.th32ThreadID,
                )?);
                if ResumeThread(thread.0) == u32::MAX {
                    return Err(windows::core::Error::from_thread());
                }
                resumed = true;
            }
            more = Thread32Next(snapshot.0, &mut entry).is_ok();
        }
        if !resumed {
            return Err(windows::core::Error::from_hresult(E_FAIL));
        }
    }
    Ok(())
}

/// Starts `command` without a console window.
pub(super) fn spawn(command: &mut Command) -> io::Result<(Child, Job)> {
    let job = kill_on_close_job()?;
    let mut child = command
        .creation_flags((CREATE_SUSPENDED | CREATE_NO_WINDOW).0)
        .spawn()?;
    // SAFETY: both handles are alive.
    let joined = unsafe { AssignProcessToJobObject(job.0.0, HANDLE(child.as_raw_handle())) }
        .and_then(|()| resume(child.id()));
    if let Err(error) = joined {
        // it never ran; the errors of ending it add nothing to the first one
        let _ = child.kill();
        let _ = child.wait();
        return Err(error.into());
    }
    Ok((child, job))
}

/// PID and creation time, which together name one process.
#[cfg(test)]
pub(super) fn identity(child: &Child) -> (u32, u64) {
    let created = crate::focus::creation_time(HANDLE(child.as_raw_handle()));
    (child.id(), created.unwrap_or(0))
}
