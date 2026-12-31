//! Opening a pinned target with its default verb, never elevated.

use std::os::windows::ffi::OsStrExt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use tt_core::quick_access::text::LaunchError;
use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CANCELLED, ERROR_FILE_NOT_FOUND, ERROR_NO_ASSOCIATION,
    ERROR_PATH_NOT_FOUND,
};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow, SW_SHOWNORMAL};
use windows::core::PCWSTR;

use super::links::has_extension;
use super::{Apartment, Presence, ShellTarget, check_exists};

/// A launch waits for a UAC prompt or a slow program; this many may wait at once.
const MAX_PENDING: usize = 4;
static PENDING: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
mod tests;

/// Why nothing was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaunchFailure {
    /// Show the `Can't find` card.
    NotFound,
    /// The user cancelled the UAC prompt (or another prompt): show nothing.
    Cancelled,
    /// Show the message of `tt_core::quick_access::text::launch_failed`.
    Failed(LaunchError),
}

/// Starts opening `target` and returns at once. `done` runs once, on the launch thread, which
/// may be much later: the call waits for a UAC prompt. The caller keeps its own 500 ms limit.
pub fn launch(target: ShellTarget, done: impl FnOnce(Result<(), LaunchFailure>) + Send + 'static) {
    let other = Err(LaunchFailure::Failed(LaunchError::Other));
    if PENDING.fetch_add(1, Ordering::SeqCst) >= MAX_PENDING {
        PENDING.fetch_sub(1, Ordering::SeqCst);
        tracing::warn!("too many launches are still pending");
        return done(other);
    }
    // the callback survives here when no thread can be started
    let slot = std::sync::Arc::new(std::sync::Mutex::new(Some(done)));
    let shared = slot.clone();
    let started = thread::Builder::new()
        .name("qa-launch".to_owned())
        .spawn(move || {
            let result = catch_unwind(AssertUnwindSafe(|| run(&target))).unwrap_or(other);
            PENDING.fetch_sub(1, Ordering::SeqCst);
            finish(&shared, result);
        });
    if started.is_err() {
        PENDING.fetch_sub(1, Ordering::SeqCst);
        finish(&slot, other);
    }
}

fn finish<F: FnOnce(Result<(), LaunchFailure>)>(
    slot: &std::sync::Mutex<Option<F>>,
    result: Result<(), LaunchFailure>,
) {
    let done = slot
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(done) = done {
        done(result);
    }
}

fn run(target: &ShellTarget) -> Result<(), LaunchFailure> {
    let started = Instant::now();
    let kind = match target {
        ShellTarget::App(_) => "app",
        ShellTarget::File(_) => "file",
        ShellTarget::Folder(_) => "folder",
    };
    let result = execute(target);
    tracing::info!(
        kind,
        ms = started.elapsed().as_millis() as u64,
        failure = ?result.err(),
        "launch"
    );
    result
}

fn execute(target: &ShellTarget) -> Result<(), LaunchFailure> {
    let other = LaunchFailure::Failed(LaunchError::Other);
    match target {
        // an unknown id could make the shell open something else
        ShellTarget::App(_) if check_exists(target) == Presence::Missing => {
            return Err(LaunchFailure::NotFound);
        }
        // a relative name would be searched for on the PATH
        ShellTarget::File(path) | ShellTarget::Folder(path) if !path.is_absolute() => {
            return Err(other);
        }
        _ => {}
    }
    let _apartment = Apartment::enter().map_err(|_| other)?;
    let file = target.parsing_name();
    let directory: Option<Vec<u16>> = working_directory(target)
        .map(|folder| folder.as_os_str().encode_wide().chain([0]).collect());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(file.as_ptr()),
        lpDirectory: directory
            .as_ref()
            .map_or(PCWSTR::null(), |folder| PCWSTR(folder.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    // SAFETY: the structure has its size set, and its strings are NUL-terminated and outlive
    // the call. The foreground permission has no preconditions and may be refused.
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        ShellExecuteExW(&mut info)
    }
    .map_err(|error| failure(&error))
}

/// An exe starts in its own folder; everything else where the shell decides.
fn working_directory(target: &ShellTarget) -> Option<&Path> {
    match target {
        ShellTarget::File(path) if has_extension(path, "exe") => path.parent(),
        _ => None,
    }
}

fn failure(error: &windows::core::Error) -> LaunchFailure {
    let is = |code: windows::Win32::Foundation::WIN32_ERROR| error.code() == code.to_hresult();
    if is(ERROR_FILE_NOT_FOUND) || is(ERROR_PATH_NOT_FOUND) {
        LaunchFailure::NotFound
    } else if is(ERROR_CANCELLED) {
        LaunchFailure::Cancelled
    } else if is(ERROR_ACCESS_DENIED) {
        LaunchFailure::Failed(LaunchError::AccessDenied)
    } else if is(ERROR_NO_ASSOCIATION) {
        LaunchFailure::Failed(LaunchError::NoApp)
    } else {
        LaunchFailure::Failed(LaunchError::Other)
    }
}
