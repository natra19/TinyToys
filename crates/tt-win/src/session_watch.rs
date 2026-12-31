//! A thread that reports that the session was locked or the PC is going to sleep.
//!
//! A hidden window gets both notices; nothing is polled.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, SyncSender};
use std::thread;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{
    RegisterSuspendResumeNotification, UnregisterSuspendResumeNotification,
};
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DEVICE_NOTIFY_WINDOW_HANDLE, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GetMessageW, MSG, PBT_APMSUSPEND, PostMessageW, PostQuitMessage, RegisterClassW, WM_CLOSE,
    WM_POWERBROADCAST, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
    WTS_SESSION_LOCK,
};
use windows::core::{PCWSTR, w};

use crate::handle::hwnd;

const CLASS_NAME: PCWSTR = w!("TinyToys_SessionWatch");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    Locked,
    /// The PC is about to sleep or hibernate.
    Suspending,
}

#[derive(Debug, thiserror::Error)]
pub enum SessionWatchError {
    #[error("the watching thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("lock and sleep cannot be watched: {0}")]
    Setup(windows::core::Error),
    #[error("the watching thread ended early")]
    Ended,
}

type Notify = Box<dyn Fn(SessionEvent)>;

thread_local! {
    /// What the window procedure of this thread tells.
    static NOTIFY: RefCell<Option<Notify>> = const { RefCell::new(None) };
}

/// Handle to the watching thread. Dropping it ends the thread; nothing is reported afterwards.
pub struct SessionWatch {
    window: isize,
    thread: Option<thread::JoinHandle<()>>,
}

impl SessionWatch {
    /// `notify` runs on the watching thread, must return quickly (Windows waits for it before
    /// sleeping) and must not drop this value.
    pub fn start(
        notify: impl Fn(SessionEvent) + Send + 'static,
    ) -> Result<Self, SessionWatchError> {
        let (ready, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("tt-session-watch".into())
            .spawn(move || run(Box::new(notify), &ready))?;
        let window = started
            .recv()
            .map_err(|_| SessionWatchError::Ended)?
            .map_err(SessionWatchError::Setup)?;
        Ok(Self {
            window,
            thread: Some(thread),
        })
    }
}

impl Drop for SessionWatch {
    fn drop(&mut self) {
        // SAFETY: a message without pointers.
        let posted =
            unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        // Without the message the thread would never end.
        if posted.is_ok()
            && let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the session watching thread panicked");
        }
    }
}

fn event_of(message: u32, wparam: usize) -> Option<SessionEvent> {
    match (message, u32::try_from(wparam).ok()?) {
        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => Some(SessionEvent::Locked),
        (WM_POWERBROADCAST, PBT_APMSUSPEND) => Some(SessionEvent::Suspending),
        _ => None,
    }
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if let Some(event) = event_of(message, w.0) {
        let told = catch_unwind(AssertUnwindSafe(|| {
            NOTIFY.with_borrow(|notify| {
                if let Some(notify) = notify {
                    notify(event);
                }
            });
        }));
        if told.is_err() {
            tracing::error!("the session watcher recovered from a panic");
        }
    }
    if message == WM_CLOSE {
        // SAFETY: ends this thread's loop.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// A window that is never shown. Top level, as broadcasts need.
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

/// Runs until the window gets `WM_CLOSE`. `ready` gets the window or why there is none.
fn run(notify: Notify, ready: &SyncSender<windows::core::Result<isize>>) {
    NOTIFY.set(Some(notify));
    let window = match create_window() {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    // SAFETY: our own window, unregistered below.
    let session = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
    // SAFETY: the same window, as the flag says.
    let power =
        unsafe { RegisterSuspendResumeNotification(HANDLE(window.0), DEVICE_NOTIFY_WINDOW_HANDLE) };
    if let Err(error) = &power {
        // The broadcast still arrives, except in Modern Standby.
        tracing::warn!(code = error.code().0, "no suspend notifications");
    }
    let answer = match &session {
        Ok(()) => Ok(window.0 as isize),
        Err(error) => Err(error.clone()),
    };
    if ready.send(answer).is_ok() && session.is_ok() {
        let mut message = MSG::default();
        // SAFETY: a standard message loop.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: the message was filled by GetMessageW.
            unsafe { DispatchMessageW(&message) };
        }
    }
    // SAFETY: registered and created above on this thread.
    unsafe {
        if let Ok(power) = power {
            let _ = UnregisterSuspendResumeNotification(power);
        }
        if session.is_ok() {
            let _ = WTSUnRegisterSessionNotification(window);
        }
        let _ = DestroyWindow(window);
    }
    NOTIFY.set(None);
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WTS_SESSION_UNLOCK};

    use super::*;

    #[test]
    fn only_lock_and_suspend_count() {
        let lock = WTS_SESSION_LOCK as usize;
        assert_eq!(
            event_of(WM_WTSSESSION_CHANGE, lock),
            Some(SessionEvent::Locked)
        );
        assert_eq!(
            event_of(WM_POWERBROADCAST, PBT_APMSUSPEND as usize),
            Some(SessionEvent::Suspending)
        );
        assert_eq!(
            event_of(WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK as usize),
            None
        );
        assert_eq!(event_of(WM_CLOSE, lock), None);
    }

    #[test]
    fn its_hidden_window_reports_and_goes_with_it() {
        let (told, heard) = mpsc::channel();
        let watch = SessionWatch::start(move |event| {
            let _ = told.send(event);
        })
        .expect("a watcher");
        // To our own window only: nothing is locked.
        // SAFETY: a message without pointers.
        unsafe {
            SendMessageW(
                hwnd(watch.window),
                WM_WTSSESSION_CHANGE,
                Some(WPARAM(WTS_SESSION_LOCK as usize)),
                Some(LPARAM(0)),
            );
        }
        let event = heard.recv_timeout(Duration::from_secs(5));
        assert_eq!(event, Ok(SessionEvent::Locked));
        drop(watch);
        // The thread has ended and its end of the channel with it.
        assert!(heard.recv_timeout(Duration::from_secs(1)).is_err());
    }
}
