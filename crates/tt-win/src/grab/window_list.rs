//! The windows a capture can be taken of, listed once when the screen is frozen.

use tt_core::capture::{Point, Rect};
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetClassNameW, GetLayeredWindowAttributes, GetWindowDisplayAffinity,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, InternalGetWindowText, IsIconic,
    IsWindowVisible, LWA_ALPHA, WDA_NONE, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};
use windows::core::BOOL;

use super::{DpiAware, GrabError};
use crate::pins::SHELL_CLASSES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureWindow {
    /// The handle value.
    pub window: isize,
    pub pid: u32,
    /// The visible frame: no invisible resize border, no shadow. May reach past the monitors.
    /// Empty when `minimized` is true.
    pub bounds: Rect,
    pub tool_window: bool,
    /// A part of Windows, such as a taskbar or a flyout, not a window of an app.
    pub shell: bool,
    /// The window asked to be left out of captures: it appears black or not at all.
    pub blocks_capture: bool,
    /// Minimised to the taskbar: listed last and disabled in the window picker.
    pub minimized: bool,
}

/// What decides whether a window is listed.
#[derive(Debug, Clone, Default)]
pub(super) struct Facts {
    pub(super) visible: bool,
    pub(super) minimized: bool,
    pub(super) cloaked: bool,
    pub(super) own: bool,
    pub(super) ex_style: u32,
    /// The whole window's opacity, when it has one.
    pub(super) alpha: Option<u8>,
    pub(super) class: String,
}

/// Visible on screen, of another program, and something a click can mean.
pub(super) fn listed(facts: &Facts) -> bool {
    let layered = facts.ex_style & WS_EX_LAYERED.0 != 0;
    // Overlays the mouse goes through would hide every window behind them.
    let click_through = layered && facts.ex_style & WS_EX_TRANSPARENT.0 != 0;
    let invisible = layered && facts.alpha == Some(0);
    // The desktop is what is left when no window is under the pointer.
    let desktop = matches!(facts.class.as_str(), "Progman" | "WorkerW");
    facts.visible
        && !facts.minimized
        && !facts.cloaked
        && !facts.own
        && !click_through
        && !invisible
        && !desktop
}

/// A minimised top-level window of another program that belongs in the window picker's
/// disabled section (same exclusions as [`listed`], without tool windows).
pub(super) fn listed_minimized(facts: &Facts) -> bool {
    let layered = facts.ex_style & WS_EX_LAYERED.0 != 0;
    let click_through = layered && facts.ex_style & WS_EX_TRANSPARENT.0 != 0;
    let invisible = layered && facts.alpha == Some(0);
    let desktop = matches!(facts.class.as_str(), "Progman" | "WorkerW");
    let tool_window = facts.ex_style & WS_EX_TOOLWINDOW.0 != 0;
    facts.visible
        && facts.minimized
        && !facts.cloaked
        && !facts.own
        && !click_through
        && !invisible
        && !desktop
        && !tool_window
}

/// Hidden by Windows itself: another virtual desktop, a suspended app.
pub(crate) fn cloaked(window: HWND) -> bool {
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

fn class(window: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

fn alpha(window: HWND) -> Option<u8> {
    let (mut alpha, mut flags) = (0, Default::default());
    // SAFETY: valid out pointers; a window without these attributes fails.
    unsafe { GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut flags)) }.ok()?;
    (flags.0 & LWA_ALPHA.0 != 0).then_some(alpha)
}

/// The visible frame of one window, also of one of this program.
pub fn window_frame(window: isize) -> Option<Rect> {
    let _dpi = DpiAware::enter();
    frame(crate::handle::hwnd(window))
}

fn frame(window: HWND) -> Option<Rect> {
    let mut r = RECT::default();
    // SAFETY: the buffer is passed with its size.
    let framed = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if framed.is_err() {
        // SAFETY: a valid out pointer; any handle value may be queried.
        unsafe { GetWindowRect(window, &mut r) }.ok()?;
    }
    (r.right > r.left && r.bottom > r.top).then(|| Rect {
        origin: Point {
            x: r.left,
            y: r.top,
        },
        width: r.right.abs_diff(r.left),
        height: r.bottom.abs_diff(r.top),
    })
}

fn read(window: HWND, own_pid: u32, include_minimized: bool) -> Option<CaptureWindow> {
    let mut pid = 0;
    // SAFETY: any handle value may be queried; none of these sends the window a message.
    let (visible, minimized, ex_style) = unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        (
            IsWindowVisible(window).as_bool(),
            IsIconic(window).as_bool(),
            GetWindowLongPtrW(window, GWL_EXSTYLE) as u32,
        )
    };
    if !visible {
        return None;
    }
    let facts = Facts {
        visible,
        minimized,
        cloaked: cloaked(window),
        own: pid == own_pid,
        ex_style,
        alpha: alpha(window),
        class: class(window),
    };
    let mut affinity = WDA_NONE.0;
    // SAFETY: a valid out pointer.
    let affinity_read = unsafe { GetWindowDisplayAffinity(window, &mut affinity) };
    let blocks_capture = affinity_read.is_ok() && affinity != WDA_NONE.0;
    let tool_window = ex_style & WS_EX_TOOLWINDOW.0 != 0;
    let shell = SHELL_CLASSES.contains(&facts.class.as_str());
    if listed(&facts) {
        return Some(CaptureWindow {
            window: window.0 as isize,
            pid,
            bounds: frame(window)?,
            tool_window,
            shell,
            blocks_capture,
            minimized: false,
        });
    }
    if include_minimized && listed_minimized(&facts) && !window_title(window.0 as isize).is_empty()
    {
        return Some(CaptureWindow {
            window: window.0 as isize,
            pid,
            bounds: Rect::default(),
            tool_window,
            shell,
            blocks_capture,
            minimized: true,
        });
    }
    None
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the vector `windows` passes to this enumeration.
    let all = unsafe { &mut *(data.0 as *mut Vec<isize>) };
    all.push(window.0 as isize);
    true.into()
}

/// The title of a window, for a label on screen; empty when it has none. Never log it.
pub fn window_title(window: isize) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the buffer is passed with its length; the text of another process's window is
    // read from the system's copy, without sending it a message.
    let length = unsafe { InternalGetWindowText(crate::handle::hwnd(window), &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// Top-level visible capturable windows from the front to the back, without ours.
pub fn windows() -> Result<Vec<CaptureWindow>, GrabError> {
    enumerate(false)
}

/// Capturable windows in z-order followed by minimised top-level windows (same exclusions).
pub fn all_windows() -> Result<Vec<CaptureWindow>, GrabError> {
    let mut list = enumerate(true)?;
    list.sort_by_key(|w| w.minimized);
    Ok(list)
}

fn enumerate(include_minimized: bool) -> Result<Vec<CaptureWindow>, GrabError> {
    let _dpi = DpiAware::enter();
    let mut all: Vec<isize> = Vec::new();
    // SAFETY: the callback only runs during this call, while `all` lives.
    unsafe { EnumWindows(Some(collect), LPARAM(&raw mut all as isize)) }?;
    let own = std::process::id();
    Ok(all
        .into_iter()
        .filter_map(|window| read(crate::handle::hwnd(window), own, include_minimized))
        .collect())
}

/// The icon of a window, falling back to its executable's icon, resampled to `size`x`size`.
/// Reuses [`crate::windows_list::icon`]. Call on a worker thread.
pub fn window_icon(window: isize, pid: u32, size: u32) -> Option<crate::process::Icon> {
    let exe = exe_path(pid);
    crate::windows_list::icon(window, None, exe.as_deref(), size)
}

pub(crate) fn exe_path(pid: u32) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;

    // SAFETY: read-only process query handle, closed by `OwnedHandle`.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let handle = crate::handle::OwnedHandle(handle);
    let mut buf = vec![0u16; 512];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` has `len` writable elements; `handle` is live.
    unsafe {
        QueryFullProcessImageNameW(
            handle.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    }
    .ok()?;
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        &buf[..len as usize],
    )))
}
