//! What the overlay needs to know about the foreground window. No process is opened.

use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::Shell::{QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState};
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, GetShellWindow, GetWindowThreadProcessId,
};

use crate::handle::hwnd;
use crate::window_style::Rect;

/// The classes of the windows that make up the desktop.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrontMonitor {
    /// As [`crate::monitors::Display::id`]. Never log it.
    pub path: String,
    pub bounds: Rect,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ForegroundFacts {
    /// The monitor of the window; `None` without a window.
    pub monitor: Option<FrontMonitor>,
    pub covers_monitor: bool,
    /// The desktop, the shell or no window at all.
    pub shell: bool,
    /// A window of this process.
    pub own: bool,
    /// The process of the window; 0 without a window. It is not opened.
    pub pid: u32,
    /// Windows reports a Direct3D exclusive full screen app.
    pub exclusive: bool,
}

pub fn foreground_facts() -> ForegroundFacts {
    // SAFETY: no preconditions.
    facts_of(unsafe { GetForegroundWindow() }.0 as isize)
}

fn exclusive() -> bool {
    // SAFETY: no preconditions.
    unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN)
}

fn is_desktop(window: isize) -> bool {
    // SAFETY: no preconditions.
    if window == unsafe { GetShellWindow() }.0 as isize {
        return true;
    }
    let mut class = [0u16; 32];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClassNameW(hwnd(window), &mut class) };
    let class = String::from_utf16_lossy(&class[..length.max(0) as usize]);
    DESKTOP_CLASSES.contains(&class.as_str())
}

/// The facts as if `window` were in front; 0 means no window.
pub fn facts_of(window: isize) -> ForegroundFacts {
    let mut pid = 0;
    // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
    let thread = unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut pid)) };
    if window == 0 || thread == 0 {
        return ForegroundFacts {
            shell: true,
            exclusive: exclusive(),
            ..ForegroundFacts::default()
        };
    }
    // SAFETY: with this flag there is always a monitor.
    let monitor = unsafe { MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST) };
    let monitor = crate::monitors::describe(monitor).map(|display| FrontMonitor {
        path: display.id,
        bounds: display.monitor.bounds,
    });
    let covers_monitor = crate::pins::fills_monitor(window).unwrap_or(false);
    ForegroundFacts {
        monitor,
        covers_monitor,
        shell: is_desktop(window),
        // SAFETY: no preconditions.
        own: pid == unsafe { GetCurrentProcessId() },
        pid,
        exclusive: exclusive(),
    }
}
