//! The window a command was started from.

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{FILETIME, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::Security::{
    GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows::Win32::System::Threading::{
    AttachThreadInput, GetCurrentProcess, GetCurrentProcessId, GetCurrentThreadId, GetProcessTimes,
    OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GW_HWNDNEXT, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowThreadProcessId, IsHungAppWindow, IsIconic,
    IsWindow, IsWindowVisible, SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow, ShowWindowAsync, WM_NULL, WS_EX_TOOLWINDOW,
};

use crate::handle::{OwnedHandle, hwnd};

const CONSOLE_CLASSES: [&str; 2] = ["ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"];
/// Activation is asynchronous across processes; wait at most this long for it.
const ACTIVATE_BOUND: Duration = Duration::from_millis(200);
const ACTIVATE_WAIT: Duration = Duration::from_millis(10);
/// How long a program may take to answer before its input state is not shared.
const ANSWER_WAIT_MS: u32 = 100;

/// True for classic console and Windows Terminal windows.
pub fn is_console_class(class: &str) -> bool {
    CONSOLE_CLASSES.contains(&class)
}

/// A window pinned to the process that owned it when it was captured, so that a
/// reused handle is not mistaken for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    window: isize,
    pid: u32,
    created: u64,
}

fn owner(window: isize) -> (u32, u32) {
    let mut pid = 0;
    // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
    let thread = unsafe { GetWindowThreadProcessId(hwnd(window), Some(&mut pid)) };
    (thread, pid)
}

fn open(pid: u32) -> Option<OwnedHandle> {
    // SAFETY: no preconditions; the handle is owned by the result.
    unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
        .ok()
        .map(OwnedHandle)
}

/// Creation time of a process as a FILETIME value.
pub(crate) fn creation_time(process: HANDLE) -> Option<u64> {
    let (mut created, mut exit, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: four valid out pointers.
    unsafe { GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user) }.ok()?;
    Some(u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime))
}

fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = HANDLE::default();
    // SAFETY: `token` is a valid out pointer.
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
    let token = OwnedHandle(token);
    // u64 elements give the alignment TOKEN_MANDATORY_LABEL needs.
    let mut buffer = [0u64; 16];
    let mut length = 0;
    // SAFETY: the buffer is passed with its size in bytes.
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr().cast()),
            size_of_val(&buffer) as u32,
            &mut length,
        )
    }
    .ok()?;
    // SAFETY: the call filled a TOKEN_MANDATORY_LABEL whose SID points into `buffer`,
    // which is alive here; the last sub-authority is the integrity level.
    unsafe {
        let label = &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>();
        let count = *GetSidSubAuthorityCount(label.Label.Sid);
        Some(*GetSidSubAuthority(
            label.Label.Sid,
            u32::from(count.checked_sub(1)?),
        ))
    }
}

impl Target {
    /// The window in the foreground now.
    pub fn foreground() -> Option<Self> {
        // SAFETY: no preconditions.
        Self::from_window(unsafe { GetForegroundWindow() }.0 as isize)
    }

    pub fn from_window(window: isize) -> Option<Self> {
        let (_, pid) = owner(window);
        if window == 0 || pid == 0 {
            return None;
        }
        let created = open(pid).and_then(|p| creation_time(p.0)).unwrap_or(0);
        Some(Self {
            window,
            pid,
            created,
        })
    }

    pub fn id(&self) -> isize {
        self.window
    }

    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn class_name(&self) -> String {
        let mut buffer = [0u16; 256];
        // SAFETY: the buffer is passed with its length.
        let length = unsafe { GetClassNameW(hwnd(self.window), &mut buffer) };
        String::from_utf16_lossy(&buffer[..length.max(0) as usize])
    }

    pub fn is_console(&self) -> bool {
        is_console_class(&self.class_name())
    }

    /// The window still exists and belongs to the same process as before.
    pub fn is_valid(&self) -> bool {
        // SAFETY: any handle value may be queried.
        let exists = unsafe { IsWindow(Some(hwnd(self.window))) }.as_bool();
        exists
            && owner(self.window).1 == self.pid
            && open(self.pid).and_then(|p| creation_time(p.0)).unwrap_or(0) == self.created
    }

    pub fn is_foreground(&self) -> bool {
        // SAFETY: no preconditions.
        unsafe { GetForegroundWindow() }.0 as isize == self.window
    }

    /// False for hidden windows, such as the one behind a tray menu.
    pub fn is_visible(&self) -> bool {
        // SAFETY: any handle value may be queried.
        unsafe { IsWindowVisible(hwnd(self.window)) }.as_bool()
    }

    /// Brings the window back to the foreground, restoring a minimized one; true when it got
    /// there and is not minimized.
    pub fn activate(&self) -> bool {
        if !self.is_valid() {
            return false;
        }
        let window = hwnd(self.window);
        // SAFETY: plain window calls on a handle that was just validated.
        unsafe {
            if IsIconic(window).as_bool() {
                // At once for a window of this thread: a posted request would wait for the
                // loop below to end.
                if owner(self.window).0 == GetCurrentThreadId() {
                    let _ = ShowWindow(window, SW_RESTORE);
                } else {
                    let _ = ShowWindowAsync(window, SW_RESTORE);
                }
            }
            if !SetForegroundWindow(window).as_bool() || !self.is_foreground() {
                attach_and_activate(self.window);
            }
        }
        let start = Instant::now();
        loop {
            // SAFETY: any handle value may be queried.
            if self.is_foreground() && !unsafe { IsIconic(window) }.as_bool() {
                return true;
            }
            if start.elapsed() >= ACTIVATE_BOUND {
                return false;
            }
            thread::sleep(ACTIVATE_WAIT);
        }
    }

    /// True when the window runs at a higher integrity level than this process,
    /// or when that cannot be found out: input to it would be dropped silently.
    pub fn is_above_us(&self) -> bool {
        // SAFETY: the pseudo handle of this process needs no closing.
        let ours = integrity(unsafe { GetCurrentProcess() });
        let theirs = open(self.pid).and_then(|p| integrity(p.0));
        match (ours, theirs) {
            (Some(ours), Some(theirs)) => theirs > ours,
            _ => true,
        }
    }
}

/// The first application window behind `window` in the stacking order: what the user was
/// likely in before. Windows of this process, tool windows and hidden ones are passed over.
pub fn below(window: isize) -> Option<Target> {
    let mut current = hwnd(window);
    // The bound keeps a changing window list from looping.
    for _ in 0..500 {
        // SAFETY: any handle value may be queried.
        current = unsafe { GetWindow(current, GW_HWNDNEXT) }.ok()?;
        // SAFETY: as above.
        let (visible, style, iconic) = unsafe {
            (
                IsWindowVisible(current).as_bool(),
                GetWindowLongPtrW(current, GWL_EXSTYLE),
                IsIconic(current).as_bool(),
            )
        };
        let tool = style & WS_EX_TOOLWINDOW.0 as isize != 0;
        let handle = current.0 as isize;
        // SAFETY: no preconditions.
        let ours = owner(handle).1 == unsafe { GetCurrentProcessId() };
        // SAFETY: any handle value may be queried.
        let titled = unsafe { GetWindowTextLengthW(current) } > 0;
        if visible && titled && !iconic && !tool && !ours {
            return Target::from_window(handle);
        }
    }
    None
}

/// Shares the foreground thread's input state so that activation is allowed.
fn attach_and_activate(window: isize) {
    // SAFETY: the threads are detached again before returning.
    unsafe {
        let front = GetForegroundWindow();
        // Attaching to a hung thread would hang this one too.
        if IsHungAppWindow(front).as_bool() || IsHungAppWindow(hwnd(window)).as_bool() {
            return;
        }
        let other = GetWindowThreadProcessId(front, None);
        let me = GetCurrentThreadId();
        // With shared input the calls below wait for the other programs, without a bound,
        // and `IsHungAppWindow` only tells after five seconds: ask both first.
        if !answers(front) || !answers(hwnd(window)) {
            return;
        }
        if other != 0 && other != me && AttachThreadInput(me, other, true).as_bool() {
            let _ = SetForegroundWindow(hwnd(window));
            let _ = BringWindowToTop(hwnd(window));
            let _ = AttachThreadInput(me, other, false);
        }
    }
}

/// Whether the program of `window` handles a message soon. No window counts as answering.
fn answers(window: HWND) -> bool {
    if window.is_invalid() {
        return true;
    }
    // SAFETY: an empty message without pointers; a stale handle makes the call fail.
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            WM_NULL,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            ANSWER_WAIT_MS,
            None,
        )
    };
    sent.0 != 0
}

#[cfg(test)]
mod tests;
