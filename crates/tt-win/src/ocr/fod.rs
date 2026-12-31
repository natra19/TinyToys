//! Installing a Windows OCR optional feature (`Language.OCR~~~<tag>~0.0.1.0`).
//!
//! TinyToys itself never runs elevated. Unpackaged builds launch Windows' own
//! `<System32>\dism.exe` once with a UAC prompt (`ShellExecuteExW`, verb `"runas"`) and a
//! fixed command line built strictly from the static allowlist in [`super::catalog`].
//! Packaged (Microsoft Store / MSIX) builds never elevate and return [`FodError::Packaged`],
//! so the UI directs the user to Windows Settings (`ms-settings:regionlanguage`).

use std::time::Duration;

use windows::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use super::catalog::{CatalogEntry, lookup};
use super::{Cancel, languages, matching};
use crate::handle::{OwnedHandle, hwnd, wide};

const POLL: Duration = Duration::from_millis(100);
/// `ERROR_SUCCESS_REBOOT_REQUIRED`
const REBOOT_REQUIRED: u32 = 3010;
/// `CBS_E_INVALID_PACKAGE` / WSUS blocks downloading optional features from Windows Update.
const WSUS_BLOCKED: u32 = 0x800F_0954;
/// `CBS_E_DOWNLOAD_FAILURE`
const DOWNLOAD_FAILED: u32 = 0x800F_0906;
/// `CBS_E_SOURCE_MISSING`
const SOURCE_MISSING: u32 = 0x800F_081F;
/// `WU_E_PT_WINHTTP_NAME_NOT_RESOLVED`
const WU_NAME_NOT_RESOLVED: u32 = 0x8024_402C;
/// WinHTTP offline / connection errors.
const WINHTTP_NAME_NOT_RESOLVED: u32 = 0x8007_2EE7;
const WINHTTP_CANNOT_CONNECT: u32 = 0x8007_2EFD;
const WINHTTP_CONNECTION_ABORTED: u32 = 0x8007_2EFE;
const WINHTTP_TIMEOUT: u32 = 0x8007_2EE2;
/// `ERROR_DISK_FULL` (HRESULT)
const DISK_FULL: u32 = 0x8007_0070;
/// `E_ACCESSDENIED`
const ACCESS_DENIED: u32 = 0x8007_0005;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FodError {
    #[error("language is not a known Windows OCR optional feature")]
    UnknownLanguage,
    #[error("packaged app cannot elevate to install Windows features")]
    Packaged,
    #[error("per-user registry override blocks elevated launch")]
    Redirected,
    #[error("administrator permission was not granted")]
    UserCancelled,
    #[error("cancelled while waiting for Windows")]
    Cancelled,
    #[error("could not reach Windows Update")]
    Offline,
    #[error("blocked by update policy (WSUS)")]
    BlockedByPolicy,
    #[error("Windows optional feature source files are missing")]
    SourceMissing,
    #[error("disk is full")]
    DiskFull,
    #[error("administrator permission was denied")]
    AccessDenied,
    #[error("Windows needs a restart before this language is ready")]
    RebootRequired,
    #[error("could not start Windows feature installer")]
    Launch,
    #[error("DISM exited with code {0:#010x}")]
    Failed(u32),
}

/// Whether the process runs inside an MSIX package (Store policy forbids elevation).
pub fn is_packaged() -> bool {
    crate::package::has_identity()
}

/// Exact fixed DISM argument string for a verified catalog entry.
///
/// Never accepts an arbitrary tag string and never passes `/LogPath` to a user-writable folder.
pub(crate) fn parameters(entry: &'static CatalogEntry) -> String {
    format!(
        "/Online /Add-Capability /CapabilityName:{} /NoRestart /Quiet",
        entry.capability
    )
}

/// Installs the Windows OCR optional feature for `tag`, showing one UAC prompt.
/// Blocks until DISM completes or `cancel` is triggered: call on a worker thread.
pub fn install(tag: &str, cancel: &Cancel) -> Result<(), FodError> {
    let system_dir = system_directory().ok_or(FodError::Launch)?;
    let env = Env {
        system_dir,
        packaged: is_packaged(),
        redirected: crate::fps_access::is_runas_redirected(),
    };
    install_with(tag, cancel, &env, &ShellDismRunner, |tag| {
        languages()
            .ok()
            .is_some_and(|list| matching(&list, tag).is_some())
    })
}

struct Env {
    system_dir: String,
    packaged: bool,
    redirected: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum RunOutcome {
    Exit(u32),
    UserCancelled,
    Cancelled,
    LaunchFailed,
}

/// Seam that lets unit tests verify tag validation, command lines and exit codes without UAC.
trait FodRunner {
    fn run(&self, program: &str, parameters: &str, directory: &str, cancel: &Cancel) -> RunOutcome;
}

fn install_with(
    tag: &str,
    cancel: &Cancel,
    env: &Env,
    runner: &impl FodRunner,
    is_installed: impl FnOnce(&str) -> bool,
) -> Result<(), FodError> {
    let entry = lookup(tag).ok_or(FodError::UnknownLanguage)?;
    if env.packaged {
        return Err(FodError::Packaged);
    }
    if env.redirected {
        tracing::warn!("per-user override of elevated launches; DISM was not started");
        return Err(FodError::Redirected);
    }
    if cancel.is_cancelled() {
        return Err(FodError::Cancelled);
    }
    let program = format!(r"{}\dism.exe", env.system_dir);
    let args = parameters(entry);
    match runner.run(&program, &args, &env.system_dir, cancel) {
        RunOutcome::UserCancelled => Err(FodError::UserCancelled),
        RunOutcome::Cancelled => Err(FodError::Cancelled),
        RunOutcome::LaunchFailed => Err(FodError::Launch),
        RunOutcome::Exit(code) => classify_exit(code, is_installed(entry.tag)),
    }
}

fn classify_exit(code: u32, installed_now: bool) -> Result<(), FodError> {
    match code {
        0 => Ok(()),
        REBOOT_REQUIRED if installed_now => Ok(()),
        REBOOT_REQUIRED => Err(FodError::RebootRequired),
        WSUS_BLOCKED => Err(FodError::BlockedByPolicy),
        DOWNLOAD_FAILED
        | WU_NAME_NOT_RESOLVED
        | WINHTTP_NAME_NOT_RESOLVED
        | WINHTTP_CANNOT_CONNECT
        | WINHTTP_CONNECTION_ABORTED
        | WINHTTP_TIMEOUT => Err(FodError::Offline),
        SOURCE_MISSING => Err(FodError::SourceMissing),
        DISK_FULL => Err(FodError::DiskFull),
        ACCESS_DENIED => Err(FodError::AccessDenied),
        other => Err(FodError::Failed(other)),
    }
}

fn system_directory() -> Option<String> {
    let mut buffer = [0u16; 260];
    // SAFETY: valid buffer with its length.
    let len = unsafe { GetSystemDirectoryW(Some(&mut buffer)) } as usize;
    if len == 0 || len >= buffer.len() {
        return None;
    }
    Some(String::from_utf16_lossy(&buffer[..len]))
}

struct ShellDismRunner;

impl FodRunner for ShellDismRunner {
    fn run(&self, program: &str, parameters: &str, directory: &str, cancel: &Cancel) -> RunOutcome {
        let (program, parameters, directory) = (wide(program), wide(parameters), wide(directory));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: hwnd(0),
            lpVerb: w!("runas"),
            lpFile: PCWSTR(program.as_ptr()),
            lpParameters: PCWSTR(parameters.as_ptr()),
            lpDirectory: PCWSTR(directory.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: strings are NUL-terminated and outlive the call; COM is released only if
        // this call initialised it.
        let started = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
            let started = ShellExecuteExW(&mut info);
            if com.is_ok() {
                CoUninitialize();
            }
            started
        };
        if let Err(error) = started {
            return if error.code() == ERROR_CANCELLED.to_hresult() {
                RunOutcome::UserCancelled
            } else {
                RunOutcome::LaunchFailed
            };
        }
        if info.hProcess.is_invalid() {
            return RunOutcome::LaunchFailed;
        }
        let process = OwnedHandle(info.hProcess);
        let millis = POLL.as_millis() as u32;
        loop {
            if cancel.is_cancelled() {
                // Medium integrity cannot terminate elevated DISM; stop waiting cleanly.
                return RunOutcome::Cancelled;
            }
            // SAFETY: valid owned process handle.
            let waited = unsafe { WaitForSingleObject(process.0, millis) };
            if waited == WAIT_OBJECT_0 {
                break;
            }
            if waited != WAIT_TIMEOUT {
                return RunOutcome::LaunchFailed;
            }
        }
        let mut code = 0;
        // SAFETY: process has exited and `code` is a valid out pointer.
        if unsafe { GetExitCodeProcess(process.0, &mut code) }.is_err() {
            return RunOutcome::LaunchFailed;
        }
        RunOutcome::Exit(code)
    }
}

#[cfg(test)]
mod tests;
