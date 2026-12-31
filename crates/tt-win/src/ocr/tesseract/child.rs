//! Running the engine: a picture to its standard input, text from its standard output, in a job
//! that ends it with us.

use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tt_core::capture::Picture;
use windows::Win32::Foundation::{E_FAIL, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
};

use super::plan::Plan;
use crate::handle::OwnedHandle;
use crate::http::Cancel;
use crate::ocr::{MAX_TEXT, picture::cut};

const LIMIT: Duration = Duration::from_secs(60);
/// How soon a cancel is noticed.
const NOTICE: Duration = Duration::from_millis(20);
/// Larger pictures are refused: the engine would need gigabytes.
const MAX_PIXELS: u64 = 40_000_000;
/// Pictures up to this size are doubled, which small screen text needs.
const DOUBLE_UP_TO: u64 = 4_000_000;
const MAX_MEMORY: usize = 2 << 30;
/// The loader's "DLL not found".
const DLL_NOT_FOUND: i32 = 0xC000_0135_u32 as i32;

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error("Tesseract is not installed")]
    NotInstalled,
    /// A file differs from the one downloaded, or something was added. Remove and download.
    #[error("the files of Tesseract were changed")]
    Damaged,
    #[error("the Microsoft Visual C++ Redistributable is missing")]
    RuntimeMissing,
    #[error("cancelled")]
    Cancelled,
    #[error("reading took too long")]
    TimedOut,
    #[error("the picture is too large")]
    PictureTooLarge,
    #[error("the picture holds more text than can be returned")]
    TooMuchText,
    /// It ended with an error or a crash.
    #[error("Tesseract failed with code {0:#010x}")]
    Failed(i32),
    #[error("Tesseract could not be run: {0}")]
    Start(io::ErrorKind),
}

impl From<io::Error> for RunError {
    fn from(error: io::Error) -> Self {
        Self::Start(error.kind())
    }
}

impl From<windows::core::Error> for RunError {
    fn from(error: windows::core::Error) -> Self {
        io::Error::from(error).into()
    }
}

pub(super) fn run(
    folder: &Path,
    plan: &Plan,
    picture: &Picture,
    cancel: &Cancel,
) -> Result<String, RunError> {
    run_within(folder, plan, picture, cancel, LIMIT)
}

pub(super) fn run_within(
    folder: &Path,
    plan: &Plan,
    picture: &Picture,
    cancel: &Cancel,
    limit: Duration,
) -> Result<String, RunError> {
    let pixels = u64::from(picture.width()) * u64::from(picture.height());
    if pixels > MAX_PIXELS {
        return Err(RunError::PictureTooLarge);
    }
    if cancel.is_cancelled() {
        return Err(RunError::Cancelled);
    }
    if pixels == 0 {
        return Ok(String::new());
    }
    let system = system_folder();
    if plan.runtime.iter().any(|dll| !system.join(dll).is_file()) {
        return Err(RunError::RuntimeMissing);
    }
    let scale = if pixels <= DOUBLE_UP_TO { 2 } else { 1 };
    let size = (picture.width(), picture.height());
    let bmp = cut(picture, (0, 0), size, scale).grey().to_bmp();
    let (status, output) = exchange(command(folder, plan, &system), &bmp, cancel, limit)?;
    match status.code() {
        Some(0) => Ok(tidy(&output)),
        Some(DLL_NOT_FOUND) => Err(RunError::RuntimeMissing),
        code => Err(RunError::Failed(code.unwrap_or(-1))),
    }
}

fn system_folder() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    PathBuf::from(root).join("System32")
}

/// Started in its own folder, with nothing of our environment: DLLs come from that folder or
/// from Windows. Paths given to it are relative, as it cannot read every Unicode path.
fn command(folder: &Path, plan: &Plan, system: &Path) -> Command {
    let mut command = Command::new(folder.join(plan.program));
    command
        .args(["stdin", "stdout", "--tessdata-dir", "tessdata", "-l", "vie"])
        .current_dir(folder)
        .env_clear()
        .env("PATH", system)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for name in ["SystemRoot", "windir", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    command
}

fn exchange(
    command: Command,
    input: &[u8],
    cancel: &Cancel,
    limit: Duration,
) -> Result<(ExitStatus, Vec<u8>), RunError> {
    let deadline = Instant::now() + limit;
    let (mut child, job) = spawn(command)?;
    let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
    let overflow = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let writer = std::thread::Builder::new()
            .name("ocr-stdin".to_owned())
            .spawn_scoped(scope, move || {
                // A program that ends early breaks the pipe; its exit code tells why.
                if let Some(mut stdin) = stdin {
                    let _ = stdin.write_all(input);
                }
            });
        let overflow = &overflow;
        let reader = std::thread::Builder::new()
            .name("ocr-stdout".to_owned())
            .spawn_scoped(scope, move || {
                let mut output = Vec::new();
                if let Some(stdout) = stdout {
                    // What was read before an error is all there is.
                    let _ = stdout.take(MAX_TEXT as u64 + 1).read_to_end(&mut output);
                }
                overflow.store(output.len() > MAX_TEXT, Ordering::Release);
                output
            });
        let ended = wait(&mut child, cancel, deadline, overflow);
        #[cfg(test)]
        peak::note(&job);
        // Ends whatever still runs, which also releases the two threads.
        drop(job);
        let _ = child.wait();
        writer?.join().map_err(|_| RunError::Failed(-1))?;
        let output = reader?.join().map_err(|_| RunError::Failed(-1))?;
        if overflow.load(Ordering::Acquire) {
            return Err(RunError::TooMuchText);
        }
        Ok((ended?, output))
    })
}

fn wait(
    child: &mut Child,
    cancel: &Cancel,
    deadline: Instant,
    overflow: &AtomicBool,
) -> Result<ExitStatus, RunError> {
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        if cancel.is_cancelled() {
            return Err(RunError::Cancelled);
        }
        if overflow.load(Ordering::Acquire) {
            return Err(RunError::TooMuchText);
        }
        if Instant::now() >= deadline {
            return Err(RunError::TimedOut);
        }
        std::thread::sleep(NOTICE);
    }
}

/// Starts suspended, joins the job, then runs: it never runs outside the job.
fn spawn(mut command: Command) -> Result<(Child, OwnedHandle), RunError> {
    let job = job()?;
    let mut child = command
        .creation_flags((CREATE_SUSPENDED | CREATE_NO_WINDOW).0)
        .spawn()?;
    // SAFETY: both handles are alive.
    let joined = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) }
        .and_then(|()| resume(child.id()));
    if let Err(error) = joined {
        // It never ran; the errors of ending it add nothing to the first one.
        let _ = child.kill();
        let _ = child.wait();
        return Err(error.into());
    }
    Ok((child, job))
}

/// Closing it ends the process; it may not start others, nor take all memory.
fn job() -> windows::core::Result<OwnedHandle> {
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    info.BasicLimitInformation.ActiveProcessLimit = 1;
    info.ProcessMemoryLimit = MAX_MEMORY;
    // SAFETY: the info struct matches the class and size passed; the new handle is owned.
    unsafe {
        let job = OwnedHandle(CreateJobObjectW(None, None)?);
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        Ok(job)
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
        while more {
            if entry.th32OwnerProcessID == pid {
                let thread = OwnedHandle(OpenThread(
                    THREAD_SUSPEND_RESUME,
                    false,
                    entry.th32ThreadID,
                )?);
                if ResumeThread(thread.0) != u32::MAX {
                    return Ok(());
                }
                return Err(windows::core::Error::from_thread());
            }
            more = Thread32Next(snapshot.0, &mut entry).is_ok();
        }
    }
    Err(windows::core::Error::from_hresult(E_FAIL))
}

/// UTF-8 lines split by `\n` as from the Windows engine: without the empty lines between
/// paragraphs and the form feed that ends a page.
fn tidy(output: &[u8]) -> String {
    let text = String::from_utf8_lossy(output);
    let lines = text.lines().map(|line| line.trim_matches(['\u{c}', ' ']));
    lines
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The most memory the last program used, for the measurements of the tests.
#[cfg(test)]
pub(super) mod peak {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use windows::Win32::System::JobObjects::{
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        QueryInformationJobObject,
    };

    use crate::handle::OwnedHandle;

    pub static BYTES: AtomicUsize = AtomicUsize::new(0);

    pub(super) fn note(job: &OwnedHandle) {
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // SAFETY: the job is open; the struct matches the class and size passed.
        let asked = unsafe {
            QueryInformationJobObject(
                Some(job.0),
                JobObjectExtendedLimitInformation,
                (&raw mut info).cast(),
                size_of_val(&info) as u32,
                None,
            )
        };
        if asked.is_ok() {
            BYTES.store(info.PeakProcessMemoryUsed, Ordering::Release);
        }
    }
}
