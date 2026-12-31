//! Processes started by a test, killed together with their descendants.

use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, NORMAL_PRIORITY_CLASS, OpenProcess, OpenThread,
    PROCESS_QUERY_LIMITED_INFORMATION, ResumeThread, THREAD_SUSPEND_RESUME,
};

use crate::handle::OwnedHandle;

/// A process in its own job object. Dropping it kills exactly that job.
pub struct ChildProcess {
    child: Child,
    job: OwnedHandle,
    created: u64,
}

pub(super) fn kill_on_close_job() -> windows::core::Result<OwnedHandle> {
    // SAFETY: the info struct matches the class and size passed.
    unsafe {
        let job = OwnedHandle(CreateJobObjectW(None, None)?);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        Ok(job)
    }
}

/// Resumes the only thread of a process created suspended.
fn resume(pid: u32) -> windows::core::Result<()> {
    // SAFETY: both handles are closed; the entry has its size set.
    unsafe {
        let snapshot = OwnedHandle(CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)?);
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut more = Thread32First(snapshot.0, &mut entry).is_ok();
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, false, entry.th32ThreadID)?;
                ResumeThread(thread);
                CloseHandle(thread)?;
            }
            more = Thread32Next(snapshot.0, &mut entry).is_ok();
        }
    }
    Ok(())
}

impl ChildProcess {
    /// Starts suspended, joins the job, then runs, so no descendant can escape. The priority is
    /// normal, also when the tests themselves run at a low one.
    pub fn spawn(command: &mut Command) -> std::io::Result<Self> {
        let job = kill_on_close_job()?;
        let flags = CREATE_SUSPENDED | NORMAL_PRIORITY_CLASS;
        let mut child = command.creation_flags(flags.0).spawn()?;
        let process = HANDLE(child.as_raw_handle());
        // SAFETY: both handles are alive.
        let joined =
            unsafe { AssignProcessToJobObject(job.0, process) }.and_then(|()| resume(child.id()));
        if let Err(error) = joined {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
        let created = crate::focus::creation_time(process).unwrap_or(0);
        Ok(Self {
            child,
            job,
            created,
        })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Creation time as a FILETIME value, the other half of the identity.
    pub fn created(&self) -> u64 {
        self.created
    }

    /// True for this process and its descendants.
    pub fn owns(&self, pid: u32) -> bool {
        // SAFETY: the process handle is owned and closed by `OwnedHandle`.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let process = OwnedHandle(process);
            let mut inside = Default::default();
            IsProcessInJob(process.0, Some(self.job.0), &mut inside).is_ok() && inside.as_bool()
        }
    }

    pub fn stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin.take()
    }

    pub fn stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }
}

impl Drop for ChildProcess {
    fn drop(&mut self) {
        // SAFETY: only members of this job are terminated.
        let _ = unsafe { TerminateJobObject(self.job.0, 1) };
        let _ = self.child.wait();
    }
}
