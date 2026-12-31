//! One running instance per key, and a way to wake it.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, LPARAM, WPARAM};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
};
use windows::core::PCWSTR;

use crate::handle::{OwnedHandle, wide};
use crate::system_window::{CLASS_NAME, second_instance_message};

/// How long to wait for a first instance that has not created its window yet.
const WINDOW_WAIT: Duration = Duration::from_secs(2);
const WINDOW_RETRY: Duration = Duration::from_millis(50);

#[derive(Debug, thiserror::Error)]
pub enum InstanceError {
    #[error("single instance: {0}")]
    Os(#[from] windows::core::Error),
    #[error("the running instance did not answer")]
    NotFound,
}

/// Proof of being the only instance; keep it for the life of the process.
pub struct InstanceLock {
    _mutex: OwnedHandle,
}

/// `None` means another process in this session already holds `key`.
pub fn acquire(key: &str) -> Result<Option<InstanceLock>, InstanceError> {
    let name = wide(&format!("Local\\TinyToys.{key}"));
    // SAFETY: `name` is NUL terminated and outlives the call.
    let mutex = OwnedHandle(unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) }?);
    // SAFETY: read directly after CreateMutexW, which sets it on success too.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    Ok((!existed).then_some(InstanceLock { _mutex: mutex }))
}

/// Sends `SystemEvent::SecondInstance` to the running instance's system window.
pub fn signal_existing(key: &str) -> Result<(), InstanceError> {
    let title = wide(key);
    let start = Instant::now();
    let window = loop {
        // SAFETY: both strings are NUL terminated.
        match unsafe { FindWindowW(CLASS_NAME, PCWSTR(title.as_ptr())) } {
            Ok(window) => break window,
            Err(_) if start.elapsed() < WINDOW_WAIT => thread::sleep(WINDOW_RETRY),
            Err(_) => return Err(InstanceError::NotFound),
        }
    };
    let mut pid = 0;
    // SAFETY: `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    // Lets the first instance come to the front; refusal is not an error.
    // SAFETY: no preconditions.
    let _ = unsafe { AllowSetForegroundWindow(pid) };
    // SAFETY: posting a registered message without pointers.
    unsafe {
        PostMessageW(
            Some(window),
            second_instance_message(),
            WPARAM(0),
            LPARAM(0),
        )
    }?;
    Ok(())
}

#[cfg(test)]
mod tests;
