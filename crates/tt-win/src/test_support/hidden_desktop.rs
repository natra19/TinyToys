//! Runs a test on a desktop of its own that is never switched to, so that its windows are
//! never seen and it can neither take the focus nor get input. The test binary starts itself
//! there as a child process: every thread of the child is on that desktop.

use std::fs::File;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_OBJECT_0,
};
use windows::Win32::System::JobObjects::{AssignProcessToJobObject, TerminateJobObject};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, GetThreadDesktop, GetUserObjectInformationW, UOI_NAME,
};
use windows::Win32::System::Threading::{
    CREATE_SUSPENDED, CreateProcessW, GetCurrentThreadId, GetExitCodeProcess, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOW, TerminateProcess, WaitForSingleObject,
};
use windows::core::{PCWSTR, PWSTR};

use super::child::kill_on_close_job;
use crate::handle::wide;

const PREFIX: &str = "tt-hidden-";
const LIMIT_MS: u32 = 60_000;
const GENERIC_ALL: u32 = 0x1000_0000;

/// The name of the desktop of the calling thread.
pub fn desktop_name() -> windows::core::Result<String> {
    let mut name = [0u16; 256];
    let mut length = 0;
    // SAFETY: the buffer is passed with its size in bytes.
    unsafe {
        let desktop = GetThreadDesktop(GetCurrentThreadId())?;
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            Some(&mut length),
        )?;
    }
    let end = name.iter().position(|&u| u == 0).unwrap_or(name.len());
    Ok(String::from_utf16_lossy(&name[..end]))
}

/// True in the child, on a hidden desktop: go on and create windows. In the parent it runs the
/// test `name` of this binary there, fails if that fails, and returns false. It never falls back
/// to the user's desktop.
pub fn on_hidden_desktop(name: &str) -> bool {
    let current = desktop_name().expect("the thread's desktop");
    if current.starts_with(PREFIX) {
        return true;
    }
    let (code, output) = run_child(name).expect("a hidden desktop and a process on it");
    println!("{output}");
    assert_eq!(code, 0, "`{name}` failed on the hidden desktop");
    false
}

fn run_child(name: &str) -> std::io::Result<(u32, String)> {
    // tests run side by side and the clock is too coarse to tell them apart
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let next = NEXT.fetch_add(1, Ordering::SeqCst);
    let desktop = format!("{PREFIX}{}-{next}", std::process::id());
    let log = tempfile::NamedTempFile::new()?;
    let out = log.reopen()?;
    let exe = std::env::current_exe()?;
    let command = format!("\"{}\" --exact {name} --nocapture", exe.display());
    let code = spawn_and_wait(&desktop, &command, &out)?;
    let mut output = String::new();
    File::open(log.path())?.read_to_string(&mut output)?;
    Ok((code, output))
}

fn spawn_and_wait(desktop: &str, command: &str, out: &File) -> windows::core::Result<u32> {
    let mut desktop = wide(desktop);
    let mut command = wide(command);
    let out = HANDLE(out.as_raw_handle());
    // SAFETY: NUL-terminated strings that outlive the calls; every handle is closed below. The
    // desktop is never switched to.
    unsafe {
        SetHandleInformation(out, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)?;
        let created = CreateDesktopW(
            PCWSTR(desktop.as_ptr()),
            None,
            None,
            Default::default(),
            GENERIC_ALL,
            None,
        )?;
        let job = kill_on_close_job()?;
        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdOutput: out,
            hStdError: out,
            ..Default::default()
        };
        let mut process = PROCESS_INFORMATION::default();
        CreateProcessW(
            None,
            Some(PWSTR(command.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_SUSPENDED,
            None,
            None,
            &startup,
            &mut process,
        )?;
        if let Err(error) = AssignProcessToJobObject(job.0, process.hProcess) {
            let _ = TerminateProcess(process.hProcess, 1);
            return Err(error);
        }
        ResumeThread(process.hThread);
        let ended = WaitForSingleObject(process.hProcess, LIMIT_MS) == WAIT_OBJECT_0;
        if !ended {
            let _ = TerminateJobObject(job.0, 1);
            let _ = WaitForSingleObject(process.hProcess, 5_000);
        }
        let mut code = 1;
        GetExitCodeProcess(process.hProcess, &mut code)?;
        CloseHandle(process.hThread)?;
        CloseHandle(process.hProcess)?;
        drop(job);
        let _ = CloseDesktop(created);
        Ok(if ended { code } else { 1 })
    }
}
