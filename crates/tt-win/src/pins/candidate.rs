//! The window the toggle hotkey was pressed on.

use windows::Win32::Foundation::{HWND, LPARAM};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GA_ROOT, GW_OWNER, GetAncestor, GetForegroundWindow, GetShellWindow,
    GetWindow,
};
use windows::core::{BOOL, PWSTR};

use super::target;
use crate::focus::Target;
use crate::handle::{OwnedHandle, hwnd};

const FRAME_HOST_CLASS: &str = "ApplicationFrameWindow";
const HOSTED_CLASS: &str = "Windows.UI.Core.CoreWindow";
/// Desktop, taskbars, Start, Search, task switchers and tray flyouts.
pub(crate) const SHELL_CLASSES: [&str; 10] = [
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "NotifyIconOverflowWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "XamlExplorerHostIslandWindow",
    "MultitaskingViewFrame",
    "ForegroundStaging",
    HOSTED_CLASS,
];
/// Owner chains are short; the bound only guards against a cycle.
const MAX_OWNERS: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub window: isize,
    /// File name of the program, of the hosted app for a Store app; empty if unknown.
    pub exe: String,
    pub title: String,
    pub topmost: bool,
    pub elevated: bool,
    /// Nearest owner first.
    pub owners: Vec<isize>,
}

/// The foreground window, unless it is part of the shell or of this process.
pub fn candidate() -> Option<Candidate> {
    // SAFETY: no preconditions; a null result is handled by `GetAncestor`.
    let window = unsafe { GetAncestor(GetForegroundWindow(), GA_ROOT) }.0 as isize;
    describe(window)
}

pub(super) fn describe(window: isize) -> Option<Candidate> {
    let found = Target::from_window(window)?;
    // SAFETY: no preconditions.
    let (ours, shell) = unsafe { (GetCurrentProcessId(), GetShellWindow().0 as isize) };
    if found.pid() == ours || window == shell || !found.is_visible() {
        return None;
    }
    let class = found.class_name();
    if SHELL_CLASSES.contains(&class.as_str()) {
        return None;
    }
    let pid = if class == FRAME_HOST_CLASS {
        hosted_pid(window, found.pid()).unwrap_or(found.pid())
    } else {
        found.pid()
    };
    Some(Candidate {
        window,
        exe: exe_name(pid).unwrap_or_default(),
        title: target::title(window),
        topmost: target::is_topmost(window),
        elevated: found.is_above_us(),
        owners: owners(window),
    })
}

fn owners(window: isize) -> Vec<isize> {
    let mut chain = Vec::new();
    let mut current = window;
    while chain.len() < MAX_OWNERS {
        // SAFETY: any handle value may be queried.
        let Ok(owner) = (unsafe { GetWindow(hwnd(current), GW_OWNER) }) else {
            break;
        };
        current = owner.0 as isize;
        chain.push(current);
    }
    chain
}

struct Hosted {
    frame_pid: u32,
    found: Option<u32>,
}

unsafe extern "system" fn find_hosted(child: HWND, data: LPARAM) -> BOOL {
    // SAFETY: `data` is the struct `hosted_pid` passes to this enumeration.
    let hosted = unsafe { &mut *(data.0 as *mut Hosted) };
    let found = Target::from_window(child.0 as isize)
        .filter(|c| c.pid() != hosted.frame_pid && c.class_name() == HOSTED_CLASS);
    hosted.found = found.map(|c| c.pid());
    hosted.found.is_none().into()
}

/// The process of the app inside a frame host window.
fn hosted_pid(window: isize, frame_pid: u32) -> Option<u32> {
    let mut hosted = Hosted {
        frame_pid,
        found: None,
    };
    let data = LPARAM(&raw mut hosted as isize);
    // SAFETY: the callback only runs during this call, while `hosted` lives.
    let _ = unsafe { EnumChildWindows(Some(hwnd(window)), Some(find_hosted), data) };
    hosted.found
}

fn exe_name(pid: u32) -> Option<String> {
    // SAFETY: no preconditions; the handle is owned by the result.
    let process =
        OwnedHandle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()? });
    let mut buffer = [0u16; 1024];
    let mut length = buffer.len() as u32;
    // SAFETY: the buffer is passed with its length, which receives the used part.
    unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut length,
        )
    }
    .ok()?;
    let path = String::from_utf16_lossy(buffer.get(..length as usize)?);
    path.rsplit('\\').next().map(str::to_owned)
}
