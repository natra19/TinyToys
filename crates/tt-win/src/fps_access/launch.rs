//! Running one program elevated, and waiting for it.

use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Threading::{GetExitCodeProcess, INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use crate::OsError;
use crate::handle::{OwnedHandle, hwnd, wide};

pub(super) enum LaunchError {
    /// The user did not allow the prompt.
    Cancelled,
    Os(OsError),
}

/// The seam that lets tests run without a prompt.
pub(super) trait Elevator {
    /// Returns the program's exit code.
    fn run(
        &self,
        program: &str,
        parameters: &str,
        directory: &str,
        owner: Option<isize>,
    ) -> Result<u32, LaunchError>;
}

pub(super) struct ShellElevator;

impl Elevator for ShellElevator {
    fn run(
        &self,
        program: &str,
        parameters: &str,
        directory: &str,
        owner: Option<isize>,
    ) -> Result<u32, LaunchError> {
        let (program, parameters, directory) = (wide(program), wide(parameters), wide(directory));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            // The calling thread has no message loop, so the launch must finish in the call.
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: hwnd(owner.unwrap_or(0)),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: PCWSTR(directory.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: the strings are NUL-terminated and outlive the call; COM is released only
        // if this call initialised it.
        let started = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let started = ShellExecuteExW(&mut info);
            if com.is_ok() {
                CoUninitialize();
            }
            started
        };
        started.map_err(|error| {
            if error.code() == ERROR_CANCELLED.to_hresult() {
                LaunchError::Cancelled
            } else {
                LaunchError::Os(error)
            }
        })?;
        if info.hProcess.is_invalid() {
            return Err(LaunchError::Os(OsError::from_thread()));
        }
        let process = OwnedHandle(info.hProcess);
        let mut code = 0;
        // SAFETY: the handle is owned and open; `code` is a valid out pointer. A failed wait
        // leaves the process running, and then the exit code is STILL_ACTIVE, not 0.
        unsafe {
            WaitForSingleObject(process.0, INFINITE);
            GetExitCodeProcess(process.0, &mut code).map_err(LaunchError::Os)?;
        }
        Ok(code)
    }
}
