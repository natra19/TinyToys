//! The package's startup task, which replaces the Run key in an MSIX package.
//!
//! Callers are on the UI thread, a single-threaded apartment that must not wait for a `WinRT`
//! operation itself. Each call therefore runs on a short-lived thread in the multithreaded
//! apartment: the task object is agile and is created there, so nothing has to be marshalled
//! back to the waiting thread. A packaged desktop app gets no consent dialog that would need
//! the UI thread. The wait is limited, so a stuck system service cannot hang the app.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::ApplicationModel::{StartupTask, StartupTaskState};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
use windows::core::HSTRING;

use crate::OsError;

const LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Disabled,
    /// Turned off in Task Manager or Settings; only the user can turn it on again.
    DisabledByUser,
    Enabled,
    DisabledByPolicy,
    EnabledByPolicy,
}

/// What Windows says now.
pub fn state(task_id: &'static str) -> Result<State, OsError> {
    on_worker(move || task(task_id)?.State().and_then(known))
}

/// Asks Windows to turn the task on; the answer is the resulting state.
pub fn enable(task_id: &'static str) -> Result<State, OsError> {
    on_worker(move || task(task_id)?.RequestEnableAsync()?.join().and_then(known))
}

/// Turns the task off; the answer is the resulting state.
pub fn disable(task_id: &'static str) -> Result<State, OsError> {
    on_worker(move || {
        let task = task(task_id)?;
        let disabled = task.Disable();
        let state = known(task.State()?)?;
        // a policy may refuse the call: the state then says why
        match state {
            State::Enabled => disabled.map(|()| state),
            _ => Ok(state),
        }
    })
}

fn task(task_id: &str) -> Result<StartupTask, OsError> {
    StartupTask::GetAsync(&HSTRING::from(task_id))?.join()
}

fn known(state: StartupTaskState) -> Result<State, OsError> {
    match state {
        StartupTaskState::Disabled => Ok(State::Disabled),
        StartupTaskState::DisabledByUser => Ok(State::DisabledByUser),
        StartupTaskState::Enabled => Ok(State::Enabled),
        StartupTaskState::DisabledByPolicy => Ok(State::DisabledByPolicy),
        StartupTaskState::EnabledByPolicy => Ok(State::EnabledByPolicy),
        _ => Err(OsError::from_hresult(E_FAIL)),
    }
}

fn on_worker<T: Send + 'static>(
    job: impl FnOnce() -> Result<T, OsError> + Send + 'static,
) -> Result<T, OsError> {
    let (sender, receiver) = mpsc::sync_channel(1);
    // not joined: after the time limit the thread is left to end by itself
    thread::Builder::new()
        .name("startup-task".to_owned())
        .spawn(move || {
            // SAFETY: a new thread, which has no apartment yet.
            let apartment = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
            let initialized = apartment.is_ok();
            // the receiver is gone only after the time limit
            let _ = sender.send(apartment.and_then(|()| job()));
            if initialized {
                // SAFETY: pairs the successful RoInitialize; the job's objects are dropped.
                unsafe { RoUninitialize() };
            }
        })
        .map_err(|_| OsError::from_hresult(E_FAIL))?;
    receiver
        .recv_timeout(LIMIT)
        .map_err(|_| OsError::from_hresult(E_FAIL))?
}
