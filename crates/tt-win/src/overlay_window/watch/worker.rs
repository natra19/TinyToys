//! The watching thread: a hidden window, its message loop and the hooks.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::SyncSender;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    EVENT_OBJECT_LOCATIONCHANGE, EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageW,
    GetWindowThreadProcessId, KillTimer, MSG, OBJID_WINDOW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetTimer, WM_APP, WM_CLOSE, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_POPUP, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows::core::{PCWSTR, w};

use super::{Notify, WatchEvent};
use crate::handle::hwnd;
use crate::overlay_window::facts::{ForegroundFacts, foreground_facts};
use crate::win_event::Hook;

const CLASS_NAME: PCWSTR = w!("TinyToys_OverlayWatch");
/// The session was locked (`wParam` 1) or unlocked (0).
const WM_LOCKED: u32 = WM_APP;
const DEBOUNCE_TIMER: usize = 1;
/// One report for a burst of events, such as a window being dragged.
const DEBOUNCE_MS: u32 = 200;

thread_local! {
    /// The hidden window of this thread.
    static SELF: Cell<isize> = const { Cell::new(0) };
    /// The window whose moves count.
    static FRONT: Cell<isize> = const { Cell::new(0) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
    /// Another window came to the front since the last report.
    static SWITCHED: Cell<bool> = const { Cell::new(false) };
}

/// Starts the one-shot timer unless it runs already, so that events cannot put it off for ever.
fn arm() {
    if !ARMED.replace(true) {
        // SAFETY: a timer on this thread's own window.
        unsafe { SetTimer(Some(hwnd(SELF.get())), DEBOUNCE_TIMER, DEBOUNCE_MS, None) };
    }
}

unsafe extern "system" fn on_event(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if window.is_invalid() || object != OBJID_WINDOW.0 || child != CHILDID_SELF as i32 {
        return;
    }
    let foreground = event == EVENT_SYSTEM_FOREGROUND;
    if foreground {
        SWITCHED.set(true);
    } else if window.0 as isize != FRONT.get() {
        return;
    }
    arm();
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_WTSSESSION_CHANGE {
        let locked = match w.0 as u32 {
            WTS_SESSION_LOCK => Some(1),
            WTS_SESSION_UNLOCK => Some(0),
            _ => None,
        };
        if let Some(locked) = locked {
            // SAFETY: a message without pointers to this window.
            let _ = unsafe { PostMessageW(Some(window), WM_LOCKED, WPARAM(locked), LPARAM(0)) };
        }
        return LRESULT(0);
    }
    if message == WM_CLOSE {
        // SAFETY: ends this thread's loop.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn create_window() -> windows::core::Result<HWND> {
    // SAFETY: static class name and procedure; registering twice fails harmlessly.
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            let error = windows::core::Error::from_thread();
            if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                return Err(error);
            }
        }
        // Never shown.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            CLASS_NAME,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )
    }
}

/// The hooks of this thread.
struct Watch {
    notify: Notify,
    last: Option<ForegroundFacts>,
    /// The (process, thread) whose moves are listened to.
    moves: Option<((u32, u32), Hook)>,
}

impl Watch {
    /// Listens to the moves of the window now in front.
    fn follow(&mut self) {
        // SAFETY: no preconditions.
        let front = unsafe { GetForegroundWindow() };
        FRONT.set(front.0 as isize);
        let mut pid = 0;
        // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
        let thread = unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        // 0 would mean every process.
        let owner = (thread != 0 && pid != 0).then_some((pid, thread));
        if self.moves.as_ref().map(|(watched, _)| *watched) == owner {
            return;
        }
        self.moves = owner.and_then(|owner| {
            let range = (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE);
            let hook = Hook::new(range, owner, 0, Some(on_event));
            if hook.is_none() {
                tracing::warn!("the foreground window's size changes are not watched");
            }
            hook.map(|hook| (owner, hook))
        });
    }

    fn report(&mut self) {
        self.follow();
        let facts = foreground_facts();
        let switched = SWITCHED.replace(false);
        if switched || self.last.as_ref() != Some(&facts) {
            self.last = Some(facts.clone());
            (self.notify)(WatchEvent::Foreground(facts));
        }
    }

    fn handle(&mut self, message: &MSG) {
        match message.message {
            WM_TIMER if message.wParam.0 == DEBOUNCE_TIMER => {
                // SAFETY: the timer of this thread's window; it fires once.
                let _ = unsafe { KillTimer(Some(message.hwnd), DEBOUNCE_TIMER) };
                ARMED.set(false);
                self.report();
            }
            WM_LOCKED => (self.notify)(WatchEvent::Locked(message.wParam.0 == 1)),
            _ => dispatch(message),
        }
    }
}

fn dispatch(message: &MSG) {
    // SAFETY: the message was filled by GetMessageW.
    unsafe { DispatchMessageW(message) };
}

/// Runs until the window gets `WM_CLOSE`. `ready` gets the window or why there is none.
pub(super) fn run(notify: Notify, ready: &SyncSender<windows::core::Result<isize>>) {
    // SAFETY: affects this thread only, so that all coordinates are physical.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let window = match create_window() {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    SELF.set(window.0 as isize);
    let range = (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND);
    let foreground = Hook::new(range, (0, 0), 0, Some(on_event));
    // SAFETY: our own window, unregistered below.
    let session = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
    if let Err(error) = &session {
        tracing::warn!(code = error.code().0, "no session notifications");
    }
    let mut watch = Watch {
        notify,
        last: None,
        moves: None,
    };
    let answer = match &foreground {
        Some(_) => Ok(window.0 as isize),
        None => Err(windows::core::Error::from_thread()),
    };
    if ready.send(answer).is_ok() && foreground.is_some() {
        if catch_unwind(AssertUnwindSafe(|| watch.report())).is_err() {
            tracing::error!("the overlay watcher recovered from a panic");
        }
        let mut message = MSG::default();
        // SAFETY: a standard message loop.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            if catch_unwind(AssertUnwindSafe(|| watch.handle(&message))).is_err() {
                tracing::error!("the overlay watcher recovered from a panic");
            }
        }
    }
    drop((watch, foreground));
    // SAFETY: created on this thread, registered above.
    unsafe {
        if session.is_ok() {
            let _ = WTSUnRegisterSessionNotification(window);
        }
        let _ = DestroyWindow(window);
    }
}
