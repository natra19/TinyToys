//! The test's side of helper processes.

use std::io::{BufRead, BufReader};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, IsWindowVisible, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_GETTEXT, WM_GETTEXTLENGTH, WM_SETTEXT,
};
use windows::core::BOOL;

use super::child::ChildProcess;
use super::helper::{ENV, READY};
use crate::focus::Target;
use crate::handle::{hwnd, wide};

const START_TIMEOUT: Duration = Duration::from_secs(20);
const EM_SETSEL: u32 = 0x00B1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditKind {
    Edit,
    RichEdit,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct WindowOptions {
    /// The window sleeps this long before it handles Ctrl+V.
    pub slow_paste: Duration,
    /// Ctrl+C promises the selection and renders it only this long after being asked.
    pub delayed_copy: Option<Duration>,
}

struct Helper {
    process: ChildProcess,
    _stdin: Option<ChildStdin>,
    frame: isize,
    edit: isize,
}

fn start(spec: &str) -> Result<Helper, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command
        .args([
            "tt_helper_process",
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(ENV, spec)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped());
    let mut process = ChildProcess::spawn(&mut command).map_err(|e| format!("helper: {e}"))?;
    let stdin = process.stdin();
    let stdout = process.stdout().ok_or("helper has no output")?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Some((_, ids)) = line.split_once(READY) {
                let mut ids = ids
                    .split_whitespace()
                    .map(|v| v.parse::<isize>().unwrap_or(0));
                // Keep draining afterwards so the helper never blocks on output.
                let _ = sender.send((ids.next().unwrap_or(0), ids.next().unwrap_or(0)));
            }
        }
    });
    let (frame, edit) = receiver
        .recv_timeout(START_TIMEOUT)
        .map_err(|_| "helper did not start (is helper_process_test! declared?)".to_string())?;
    Ok(Helper {
        process,
        _stdin: stdin,
        frame,
        edit,
    })
}

fn message(window: isize, id: u32, w: usize, l: isize) -> usize {
    let mut result = 0;
    // SAFETY: callers pass only messages Windows marshals across processes, with
    // pointers that stay valid for this synchronous call.
    unsafe {
        SendMessageTimeoutW(
            hwnd(window),
            id,
            WPARAM(w),
            LPARAM(l),
            SMTO_ABORTIFHUNG,
            5000,
            Some(&mut result),
        );
    }
    result
}

pub(crate) fn window_text(window: isize) -> String {
    let length = message(window, WM_GETTEXTLENGTH, 0, 0);
    let mut buffer = vec![0u16; length + 2];
    let copied = message(
        window,
        WM_GETTEXT,
        buffer.len(),
        buffer.as_mut_ptr() as isize,
    );
    String::from_utf16_lossy(&buffer[..copied.min(length + 1)])
}

/// A window with one multiline edit control, in its own process.
pub struct TestWindow {
    helper: Helper,
}

impl TestWindow {
    pub fn open(kind: EditKind, options: WindowOptions) -> Result<Self, String> {
        let kind = if kind == EditKind::Edit {
            "edit"
        } else {
            "rich"
        };
        let copy = options
            .delayed_copy
            .map_or("-".into(), |d| d.as_millis().to_string());
        let helper = start(&format!("{kind} {} {copy}", options.slow_paste.as_millis()))?;
        Ok(Self { helper })
    }

    pub fn target(&self) -> Result<Target, String> {
        Target::from_window(self.helper.frame).ok_or_else(|| "test window is gone".into())
    }

    pub fn process(&self) -> &ChildProcess {
        &self.helper.process
    }

    /// Brings the window to the front, nudging the mouse by nothing if Windows
    /// does not yet allow this process to do so.
    pub fn focus(&self) -> bool {
        let Ok(target) = self.target() else {
            return false;
        };
        if target.activate() {
            return true;
        }
        super::input::nudge();
        target.activate()
    }

    /// Text with line ends as `\n`.
    pub fn text(&self) -> String {
        window_text(self.helper.edit)
            .replace("\r\n", "\n")
            .replace('\r', "\n")
    }

    pub fn set_text(&self, text: &str) {
        let text = wide(text);
        message(self.helper.edit, WM_SETTEXT, 0, text.as_ptr() as isize);
    }

    pub fn select_all(&self) {
        message(self.helper.edit, EM_SETSEL, 0, -1);
    }

    /// Removes the selection, leaving the caret at the end.
    pub fn select_none(&self) {
        let end = message(self.helper.edit, WM_GETTEXTLENGTH, 0, 0);
        message(self.helper.edit, EM_SETSEL, end, end as isize);
    }
}

/// Another process that keeps the clipboard open for a while.
pub struct ClipboardHolder {
    _helper: Helper,
}

impl ClipboardHolder {
    /// Returns once the clipboard is held.
    pub fn hold(time: Duration) -> Result<Self, String> {
        Ok(Self {
            _helper: start(&format!("hold {}", time.as_millis()))?,
        })
    }
}

/// Another process that offers text through delayed rendering.
pub struct DelayedSource {
    _helper: Helper,
}

impl DelayedSource {
    /// `render_after: None` never answers a request for the data.
    pub fn start(render_after: Option<Duration>) -> Result<Self, String> {
        let time = render_after.map_or("never".into(), |d| d.as_millis().to_string());
        Ok(Self {
            _helper: start(&format!("delayed {time}"))?,
        })
    }
}

/// The title of a window.
pub fn window_title(window: isize) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetWindowTextW(hwnd(window), &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the vector passed by `find_window`, alive during the call.
    unsafe { (*(list.0 as *mut Vec<isize>)).push(window.0 as isize) };
    true.into()
}

/// A visible top-level window of `process` or its descendants whose title
/// contains `title`.
pub fn find_window(process: &ChildProcess, title: &str) -> Option<Target> {
    let mut windows: Vec<isize> = Vec::new();
    // SAFETY: the callback only runs during this call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&raw mut windows as isize)) };
    windows
        .into_iter()
        // SAFETY: any handle may be queried.
        .filter(|&w| unsafe { IsWindowVisible(hwnd(w)) }.as_bool())
        .filter(|&w| window_title(w).contains(title))
        .filter_map(Target::from_window)
        .find(|t| process.owns(t.pid()))
}
