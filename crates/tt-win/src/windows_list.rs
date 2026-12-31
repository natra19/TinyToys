//! The top-level windows of the desktop, read once when asked, and their icons.
//!
//! What is returned holds titles and paths: never log it.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetForegroundWindow, GetWindowThreadProcessId, IsHungAppWindow, IsWindow,
};
use windows::core::BOOL;

use tt_core::switcher::Snapshot;

use crate::handle::hwnd;

mod app;
mod facts;
mod icon;
#[cfg(feature = "test-support")]
pub mod test_windows;
#[cfg(test)]
mod tests;

pub use icon::{icon, icon_native};

#[derive(Debug, thiserror::Error)]
pub enum ListError {
    #[error("listing windows: {0}")]
    Os(#[from] windows::core::Error),
}

/// Whether a listed window can still be switched to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Ready,
    /// Destroyed, or the handle now belongs to another process.
    Gone,
    Hung,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Detail {
    Full,
    /// No file descriptions, AppsFolder names or elevation.
    Identity,
}

/// Every top-level window in stacking order with all the switcher needs. Runs on the calling
/// thread and sends nothing to other programs, so a hung one does not block it.
pub fn read() -> Result<Snapshot, ListError> {
    snapshot(Detail::Full)
}

/// The same without `description`, `display_name` and `elevated`: enough to tell which
/// apps are running.
pub fn read_fast() -> Result<Snapshot, ListError> {
    snapshot(Detail::Identity)
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the vector `handles` passes to this enumeration.
    let all = unsafe { &mut *(data.0 as *mut Vec<isize>) };
    all.push(window.0 as isize);
    true.into()
}

fn handles() -> Result<Vec<isize>, ListError> {
    let mut all: Vec<isize> = Vec::new();
    // SAFETY: the callback only runs during this call, while `all` lives.
    unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) }?;
    Ok(all)
}

fn snapshot(detail: Detail) -> Result<Snapshot, ListError> {
    // The shell lookups need COM; this gives threads without it the multithreaded
    // apartment and leaves the others as they are. The cookie is never released.
    static MTA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    // SAFETY: no preconditions.
    MTA.get_or_init(|| unsafe { CoIncrementMTAUsage() }.is_ok());
    let mut apps = app::Cache::new(detail);
    let windows = handles()?
        .into_iter()
        .map(|window| facts::read(window, &mut apps))
        .collect();
    // SAFETY: no preconditions.
    let foreground = unsafe { GetForegroundWindow() }.0 as isize;
    Ok(Snapshot {
        windows,
        foreground,
    })
}

fn process_id(window: isize) -> u32 {
    let mut pid = 0;
    // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut pid)) };
    pid
}

/// Ask right before switching.
pub fn state(window: isize, pid: u32) -> WindowState {
    // SAFETY: any handle value may be queried.
    let (exists, hung) = unsafe {
        (
            IsWindow(Some(hwnd(window))).as_bool(),
            IsHungAppWindow(hwnd(window)).as_bool(),
        )
    };
    if !exists || process_id(window) != pid {
        WindowState::Gone
    } else if hung {
        WindowState::Hung
    } else {
        WindowState::Ready
    }
}
