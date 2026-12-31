//! Which processes own a window a user sees, as Task Manager's "Apps", and which of those
//! windows are not responding.

use std::collections::HashSet;

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowThreadProcessId,
    IsHungAppWindow, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;

use crate::window_at;

#[derive(Debug, Default)]
pub(super) struct AppWindows {
    pub(super) owners: HashSet<u32>,
    /// Processes with a window of theirs that does not answer.
    pub(super) hung: HashSet<u32>,
}

/// PIDs owning a visible, non-cloaked top-level window without an owner that is not a tool
/// window (the desktop is one). Empty if the windows cannot be listed.
pub(super) fn app_windows() -> AppWindows {
    let mut found = AppWindows::default();
    let out = LPARAM(&raw mut found as isize);
    // SAFETY: the callback only runs during this call, while `found` is alive.
    if let Err(error) = unsafe { EnumWindows(Some(collect), out) } {
        tracing::warn!(code = error.code().0, "could not list windows");
    }
    found
}

/// The process to mark for an app window that does not answer. A packaged app is asked
/// through its own window inside the frame, not through the frame host's. Windows' ghost
/// windows always count as hung and would mark the process that draws them.
fn hung_process(window: HWND, owner: u32) -> Option<u32> {
    let (asked, pid) = window_at::hosted_app(window).unwrap_or((window, owner));
    // SAFETY: any handle value may be asked about.
    let hung = unsafe { IsHungAppWindow(asked) }.as_bool();
    (hung && !window_at::is_ghost(asked)).then_some(pid)
}

fn is_app_window(window: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: any handle value may be queried; `cloaked` has the size passed.
    unsafe {
        if !IsWindowVisible(window).as_bool()
            || GetWindow(window, GW_OWNER).is_ok_and(|owner| !owner.0.is_null())
            || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        {
            return false;
        }
        let read = DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of_val(&cloaked) as u32,
        );
        read.is_err() || cloaked == 0
    }
}

unsafe extern "system" fn collect(window: HWND, out: LPARAM) -> BOOL {
    if is_app_window(window) {
        let mut pid = 0;
        // SAFETY: a valid out pointer.
        unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
        // SAFETY: `out` is the struct `app_windows` passes in.
        let found = unsafe { &mut *(out.0 as *mut AppWindows) };
        found.owners.insert(pid);
        found.hung.extend(hung_process(window, pid));
    }
    true.into()
}
