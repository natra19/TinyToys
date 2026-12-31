//! WinEvent hooks. The callback only queues; the pins thread does the work.

use std::cell::RefCell;
use std::panic::catch_unwind;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, EVENT_OBJECT_CLOAKED, EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_REORDER,
    EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND,
    EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MOVESIZEEND, GetDesktopWindow, OBJID_CLIENT,
    OBJID_WINDOW, PostThreadMessageW, WINEVENT_SKIPOWNPROCESS,
};

use super::WM_WAKE;
use crate::win_event::Hook;

/// The ranges listened to in each pinned process.
const PER_PROCESS: [(u32, u32); 5] = [
    // Destroy, show, hide.
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE),
    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE),
    (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
    (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WindowEvent {
    pub event: u32,
    pub window: isize,
}

thread_local! {
    static QUEUE: RefCell<Vec<WindowEvent>> = const { RefCell::new(Vec::new()) };
}

/// The events since the last call, repeats removed.
pub(super) fn take_events() -> Vec<WindowEvent> {
    QUEUE.with_borrow_mut(std::mem::take)
}

fn push(event: WindowEvent) {
    QUEUE.with_borrow_mut(|queue| {
        if queue.contains(&event) {
            return;
        }
        if queue.is_empty() {
            // Callbacks run inside GetMessage, which does not return by itself.
            // SAFETY: a message to this thread without pointers.
            let _ =
                unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_WAKE, WPARAM(0), LPARAM(0)) };
        }
        queue.push(event);
    });
}

unsafe extern "system" fn callback(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // A change of the top-level stacking order is reported once, for the client area
    // of the desktop, and not for the windows that moved.
    let wanted = if event == EVENT_OBJECT_REORDER {
        // SAFETY: no preconditions.
        object == OBJID_CLIENT.0 && window == unsafe { GetDesktopWindow() }
    } else {
        object == OBJID_WINDOW.0
    };
    if window.is_invalid() || !wanted || child != CHILDID_SELF as i32 {
        return;
    }
    let window = window.0 as isize;
    // A panic must not cross into Windows.
    let _ = catch_unwind(|| push(WindowEvent { event, window }));
}

fn hook(min: u32, max: u32, pid: u32) -> Option<Hook> {
    Hook::new(
        (min, max),
        (pid, 0),
        WINEVENT_SKIPOWNPROCESS,
        Some(callback),
    )
}

/// The hooks that exist while something is pinned.
#[derive(Default)]
pub(super) struct Hooks {
    /// Foreground and stacking order changes of any process.
    global: Vec<Hook>,
    processes: Vec<(u32, Vec<Hook>)>,
}

impl Hooks {
    /// Makes the hooks match the pinned processes. False if any could not be set.
    pub(super) fn watch(&mut self, pids: &[u32]) -> bool {
        self.processes.retain(|(pid, _)| pids.contains(pid));
        if pids.is_empty() {
            self.global.clear();
            return true;
        }
        if self.global.is_empty() {
            let global = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_REORDER];
            self.global = global.iter().filter_map(|&e| hook(e, e, 0)).collect();
        }
        let mut complete = self.global.len() == 2;
        for &pid in pids {
            // Process 0 means every process to `SetWinEventHook`.
            if pid == 0 || self.processes.iter().any(|(p, _)| *p == pid) {
                continue;
            }
            let hooks: Option<Vec<Hook>> = PER_PROCESS
                .iter()
                .map(|&(min, max)| hook(min, max, pid))
                .collect();
            match hooks {
                Some(hooks) => self.processes.push((pid, hooks)),
                None => complete = false,
            }
        }
        complete
    }

    #[cfg(feature = "test-support")]
    pub(super) fn count(&self) -> usize {
        self.global.len() + self.processes.iter().map(|(_, h)| h.len()).sum::<usize>()
    }
}
