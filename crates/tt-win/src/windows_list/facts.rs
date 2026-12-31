//! The raw facts of one window.

use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL, MonitorFromRect, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetLastActivePopup, GetPropW,
    GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW, IsHungAppWindow, IsIconic,
    IsWindowVisible, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
};
use windows::core::{BOOL, w};

use tt_core::switcher::RawWindow;

use super::app::Cache;
use super::process_id;
use crate::handle::hwnd;

const FRAME_CLASS: &str = "ApplicationFrameWindow";
const CORE_CLASS: &str = "Windows.UI.Core.CoreWindow";

pub(super) fn class(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Reads the text the system keeps; it does not ask the other program.
fn title(window: HWND) -> String {
    let mut buffer = [0u16; 1024];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

pub(super) fn cloaked(window: HWND) -> bool {
    let mut value = 0u32;
    // SAFETY: the buffer is passed with its size.
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED,
            (&raw mut value).cast(),
            size_of_val(&value) as u32,
        )
    };
    read.is_ok() && value != 0
}

struct Hosted {
    frame_pid: u32,
    found: Option<u32>,
}

unsafe extern "system" fn find_hosted(child: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the struct `hosted_pid` passes to this enumeration.
    let hosted = unsafe { &mut *(data.0 as *mut Hosted) };
    let pid = process_id(child.0 as isize);
    if pid != hosted.frame_pid && class(child) == CORE_CLASS {
        hosted.found = Some(pid);
    }
    hosted.found.is_none().into()
}

/// The process of the app inside a frame host window.
fn hosted_pid(window: HWND, frame_pid: u32) -> Option<u32> {
    let mut hosted = Hosted {
        frame_pid,
        found: None,
    };
    let data = LPARAM(&raw mut hosted as isize);
    // SAFETY: the callback only runs during this call, while `hosted` lives.
    let _ = unsafe { EnumChildWindows(Some(window), Some(find_hosted), data) };
    hosted.found
}

/// Where the window is: whether on any monitor, and which.
fn placement(window: HWND, minimized: bool) -> (bool, isize) {
    let mut bounds = RECT::default();
    // SAFETY: valid pointers; any handle value may be queried.
    let monitor = unsafe {
        if minimized {
            // A minimized window is parked outside; its monitor is where it comes back.
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)
        } else if GetWindowRect(window, &mut bounds).is_ok() {
            MonitorFromRect(&bounds, MONITOR_DEFAULTTONULL)
        } else {
            Default::default()
        }
    };
    (!monitor.is_invalid(), monitor.0 as isize)
}

/// Hidden and cloaked windows are never listed, so only their place in the owner chain is
/// read.
pub(super) fn read(window: isize, apps: &mut Cache) -> RawWindow {
    let handle = hwnd(window);
    // SAFETY: any handle value may be queried.
    let (visible, owner) = unsafe {
        (
            IsWindowVisible(handle).as_bool(),
            GetWindow(handle, GW_OWNER).map_or(0, |o| o.0 as isize),
        )
    };
    let mut raw = RawWindow {
        window,
        owner,
        visible,
        cloaked: visible && cloaked(handle),
        ..RawWindow::default()
    };
    if !visible || raw.cloaked {
        return raw;
    }
    // SAFETY: any handle value may be queried; the property name is a constant.
    let (style, popup, deleted, minimized, hung) = unsafe {
        (
            GetWindowLongPtrW(handle, GWL_EXSTYLE) as u32,
            GetLastActivePopup(handle).0 as isize,
            !GetPropW(handle, w!("ITaskList_Deleted")).0.is_null(),
            IsIconic(handle).as_bool(),
            IsHungAppWindow(handle).as_bool(),
        )
    };
    raw.pid = process_id(window);
    raw.title = title(handle);
    raw.class = class(handle);
    raw.last_active_popup = popup;
    raw.task_list_deleted = deleted;
    raw.tool_window = style & WS_EX_TOOLWINDOW.0 != 0;
    raw.app_window = style & WS_EX_APPWINDOW.0 != 0;
    raw.no_activate = style & WS_EX_NOACTIVATE.0 != 0;
    raw.topmost = style & WS_EX_TOPMOST.0 != 0;
    raw.minimized = minimized;
    raw.hung = hung;
    (raw.on_screen, raw.monitor) = placement(handle, minimized);
    let app_pid = (raw.class == FRAME_CLASS)
        .then(|| hosted_pid(handle, raw.pid))
        .flatten()
        .unwrap_or(raw.pid);
    apps.fill(&mut raw, app_pid);
    raw
}
