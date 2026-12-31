//! Ending and changing a process, always through a handle that was checked against the
//! identity.

use std::ffi::c_void;

use tt_core::perf::Priority;
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{
    ABOVE_NORMAL_PRIORITY_CLASS, BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcessId,
    GetPriorityClass, GetProcessInformation, HIGH_PRIORITY_CLASS, IDLE_PRIORITY_CLASS,
    NORMAL_PRIORITY_CLASS, PROCESS_CREATION_FLAGS, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
    PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_INFORMATION, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE, ProcessPowerThrottling, SetPriorityClass, SetProcessInformation,
    TerminateProcess, WaitForSingleObject,
};

use super::{ProcessError, ProcessIdentity, facts, open};
use crate::handle::OwnedHandle;

/// PID 0 is the idle process, PID 4 the kernel.
const KERNEL_PIDS: [u32; 2] = [0, 4];
/// How long a refused call waits for a process that is already exiting.
const EXIT_WAIT_MS: u32 = 500;
const CLASSES: [(Priority, PROCESS_CREATION_FLAGS); 5] = [
    (Priority::Low, IDLE_PRIORITY_CLASS),
    (Priority::BelowNormal, BELOW_NORMAL_PRIORITY_CLASS),
    (Priority::Normal, NORMAL_PRIORITY_CLASS),
    (Priority::AboveNormal, ABOVE_NORMAL_PRIORITY_CLASS),
    (Priority::High, HIGH_PRIORITY_CLASS),
];

/// What a [`Target`] is opened for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rights {
    /// End it.
    End,
    /// Change its priority and efficiency mode.
    Change,
}

/// An open process that was the listed one when opened. Holding it keeps Windows from giving
/// its PID to another process.
#[derive(Debug)]
pub struct Target {
    process: OwnedHandle,
    identity: ProcessIdentity,
}

// SAFETY: a process handle is valid on every thread of the process.
unsafe impl Send for Target {}

impl Target {
    /// Refuses the idle and kernel processes, this process and critical ones (`Critical`), a
    /// process that exited or whose creation time differs (`Gone`), and one Windows does not
    /// let us open (`AccessDenied`).
    pub fn open(identity: ProcessIdentity, rights: Rights) -> Result<Self, ProcessError> {
        // SAFETY: no preconditions.
        let own = unsafe { GetCurrentProcessId() };
        if KERNEL_PIDS.contains(&identity.pid) || identity.pid == own {
            return Err(ProcessError::Critical);
        }
        // Checked first with the weakest right, so that a reused PID reads as `Gone` even if
        // its new owner is protected. It is held while the second handle is opened.
        let checked = open::query(identity)?;
        let wanted = match rights {
            Rights::End => PROCESS_TERMINATE,
            Rights::Change => PROCESS_SET_INFORMATION,
        };
        let process = open::open_with(
            identity.pid,
            wanted | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
        )?;
        drop(checked);
        open::check_identity(process.0, identity)?;
        let target = Self { process, identity };
        target.ensure_touchable()?;
        Ok(target)
    }

    pub fn identity(&self) -> ProcessIdentity {
        self.identity
    }

    /// Terminates it. It may still be exiting when this returns.
    pub fn end(&self) -> Result<(), ProcessError> {
        self.ensure_touchable()?;
        // SAFETY: the handle is open with PROCESS_TERMINATE or the call fails.
        unsafe { TerminateProcess(self.process.0, 1) }.map_err(|error| self.failure(error))
    }

    pub fn priority(&self) -> Result<Priority, ProcessError> {
        priority_of(self.process.0)
    }

    pub fn efficiency_mode(&self) -> Result<bool, ProcessError> {
        efficiency_of(self.process.0)
    }

    /// Sets and reads back the priority; the old one is kept if it does not take.
    pub fn set_priority(&self, priority: Priority) -> Result<(), ProcessError> {
        self.ensure_touchable()?;
        keeping_class(
            self.priority_class(),
            || self.apply_priority(priority),
            |before| {
                // Best effort: the error of the change is the one to report.
                let _ = self.set_class(PROCESS_CREATION_FLAGS(before));
            },
        )
    }

    /// On: EcoQoS plus idle priority. Off: the throttling goes back to Windows' choice and the
    /// priority to `restore`, else Normal. If one of the two fails, the other is undone.
    pub fn set_efficiency(&self, on: bool, restore: Option<Priority>) -> Result<(), ProcessError> {
        self.ensure_touchable()?;
        let (before, priority) = if on {
            (self.throttling().unwrap_or(throttled(false)), Priority::Low)
        } else {
            (
                self.throttling().unwrap_or(throttled(true)),
                restore.unwrap_or(Priority::Normal),
            )
        };
        pair(
            || self.set_throttling(throttled(on)),
            // puts the priority class back if the new one does not take
            || self.set_priority(priority),
            || self.set_throttling(before),
        )
    }

    fn apply_priority(&self, priority: Priority) -> Result<(), ProcessError> {
        self.set_class(class_of(priority))?;
        if self.priority()? == priority {
            Ok(())
        } else {
            Err(ProcessError::NotApplied)
        }
    }

    fn priority_class(&self) -> u32 {
        // SAFETY: the handle is open.
        unsafe { GetPriorityClass(self.process.0) }
    }

    fn set_class(&self, class: PROCESS_CREATION_FLAGS) -> Result<(), ProcessError> {
        // SAFETY: the handle is open.
        unsafe { SetPriorityClass(self.process.0, class) }.map_err(|error| self.failure(error))
    }

    fn throttling(&self) -> Result<PROCESS_POWER_THROTTLING_STATE, ProcessError> {
        throttling_of(self.process.0)
    }

    fn set_throttling(&self, state: PROCESS_POWER_THROTTLING_STATE) -> Result<(), ProcessError> {
        // SAFETY: the struct matches the class and size passed.
        unsafe {
            SetProcessInformation(
                self.process.0,
                ProcessPowerThrottling,
                (&raw const state).cast::<c_void>(),
                size_of_val(&state) as u32,
            )
        }
        .map_err(|error| self.failure(error))
    }

    /// Still running and not critical, asked of the held handle.
    fn ensure_touchable(&self) -> Result<(), ProcessError> {
        if self.exited() {
            return Err(ProcessError::Gone);
        }
        if facts::is_critical(self.process.0)? {
            return Err(ProcessError::Critical);
        }
        Ok(())
    }

    fn exited(&self) -> bool {
        self.exits_within(0)
    }

    fn exits_within(&self, milliseconds: u32) -> bool {
        // SAFETY: the handle is open with SYNCHRONIZE; the wait is bounded.
        unsafe { WaitForSingleObject(self.process.0, milliseconds) == WAIT_OBJECT_0 }
    }

    fn failure(&self, error: windows::core::Error) -> ProcessError {
        let denied = error.code() == ERROR_ACCESS_DENIED.to_hresult();
        // A process that is exiting but not yet signalled denies every call.
        if self.exits_within(if denied { EXIT_WAIT_MS } else { 0 }) {
            ProcessError::Gone
        } else if denied {
            ProcessError::AccessDenied
        } else {
            error.into()
        }
    }
}

/// Does `first` then `second`; a failed `second` undoes `first`.
fn pair<E>(
    first: impl FnOnce() -> Result<(), E>,
    second: impl FnOnce() -> Result<(), E>,
    undo: impl FnOnce() -> Result<(), E>,
) -> Result<(), E> {
    first()?;
    second().inspect_err(|_| {
        // Best effort: the error of the second step is the one to report.
        let _ = undo();
    })
}

/// Runs `change`; if it fails, puts the priority class seen before (0: unknown) back.
fn keeping_class<E>(
    before: u32,
    change: impl FnOnce() -> Result<(), E>,
    put_back: impl FnOnce(u32),
) -> Result<(), E> {
    change().inspect_err(|_| {
        if before != 0 {
            put_back(before);
        }
    })
}

/// EcoQoS on, or left to Windows.
fn throttled(on: bool) -> PROCESS_POWER_THROTTLING_STATE {
    let mask = if on {
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED
    } else {
        0
    };
    PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: mask,
        StateMask: mask,
    }
}

fn class_of(priority: Priority) -> PROCESS_CREATION_FLAGS {
    match priority {
        Priority::Low => IDLE_PRIORITY_CLASS,
        Priority::BelowNormal => BELOW_NORMAL_PRIORITY_CLASS,
        Priority::Normal => NORMAL_PRIORITY_CLASS,
        Priority::AboveNormal => ABOVE_NORMAL_PRIORITY_CLASS,
        Priority::High => HIGH_PRIORITY_CLASS,
    }
}

/// `NotApplied` for Realtime, which is not offered.
pub(super) fn priority_of(process: HANDLE) -> Result<Priority, ProcessError> {
    // SAFETY: the caller passes an open handle.
    let class = unsafe { GetPriorityClass(process) };
    if class == 0 {
        return Err(windows::core::Error::from_thread().into());
    }
    CLASSES
        .iter()
        .find(|(_, flags)| flags.0 == class)
        .map(|(priority, _)| *priority)
        .ok_or(ProcessError::NotApplied)
}

fn throttling_of(process: HANDLE) -> Result<PROCESS_POWER_THROTTLING_STATE, ProcessError> {
    let mut state = throttled(false);
    // SAFETY: the struct matches the class and size passed; `Version` is set as required.
    unsafe {
        GetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw mut state).cast::<c_void>(),
            size_of_val(&state) as u32,
        )
    }?;
    Ok(state)
}

/// Efficiency mode is both: EcoQoS and idle priority.
pub(super) fn efficiency_of(process: HANDLE) -> Result<bool, ProcessError> {
    let state = throttling_of(process)?;
    let eco = state.ControlMask & state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0;
    Ok(eco && priority_of(process).is_ok_and(|priority| priority == Priority::Low))
}

#[cfg(test)]
mod tests;
