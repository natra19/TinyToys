//! Takes the Windows capture keys through a low-level keyboard hook, the only way past the
//! shell, which owns Win+Shift+S and Win+Shift+R.
//!
//! The hook has a thread of its own that does nothing else, so that it answers at once: Windows
//! removes a hook that is slow, silently. It is therefore installed again after an unlock, a
//! resume and a display change. Windows gives a hook of this program no keys while an elevated
//! window is in front. No key is ever logged.

mod decide;

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, SyncSender};
use std::thread;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG, PBT_APMRESUMEAUTOMATIC, PostMessageW, PostQuitMessage,
    RegisterClassW, SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_CLOSE,
    WM_DISPLAYCHANGE, WM_KEYDOWN, WM_POWERBROADCAST, WM_SYSKEYDOWN, WM_WTSSESSION_CHANGE,
    WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP, WTS_SESSION_UNLOCK,
};
use windows::core::{PCWSTR, w};

pub use decide::CaptureKey;
use decide::{Keys, Verdict};

use crate::handle::hwnd;
use crate::input::{OWN_INPUT, held_modifiers};
use crate::system_window::{SystemWindow, WM_CAPTURE_KEY};

const CLASS_NAME: PCWSTR = w!("TinyToys_CaptureKeys");

#[derive(Debug, thiserror::Error)]
pub enum CaptureKeysError {
    #[error("the keyboard thread could not start: {0}")]
    Thread(#[from] std::io::Error),
    #[error("the keyboard cannot be watched: {0}")]
    Setup(windows::core::Error),
    #[error("the keyboard thread ended early")]
    Ended,
}

/// What the callbacks of the hook thread work with.
struct Watch {
    keys: Keys,
    /// The system window the presses are posted to.
    target: isize,
    hook: Option<HHOOK>,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

/// The capture keys are TinyToys' while this lives. Dropping it removes the hook and ends the
/// thread.
pub struct CaptureKeys {
    window: isize,
    thread: Option<thread::JoinHandle<()>>,
}

impl SystemWindow {
    /// Takes the capture keys; presses arrive at this window as `SystemEvent::CaptureKey`.
    pub fn hook_capture_keys(&self) -> Result<CaptureKeys, CaptureKeysError> {
        let target = self.id();
        let (ready, started) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("tt-capture-keys".into())
            .spawn(move || run(target, &ready))?;
        let window = started
            .recv()
            .map_err(|_| CaptureKeysError::Ended)?
            .map_err(CaptureKeysError::Setup)?;
        Ok(CaptureKeys {
            window,
            thread: Some(thread),
        })
    }
}

impl Drop for CaptureKeys {
    fn drop(&mut self) {
        // SAFETY: a message without pointers.
        let posted =
            unsafe { PostMessageW(Some(hwnd(self.window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        // Without the message the thread would never end.
        if posted.is_ok()
            && let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("the keyboard thread panicked");
        }
    }
}

/// What to do with one event. `None` passes it on.
fn take(info: &KBDLLHOOKSTRUCT, down: bool) -> Option<Verdict> {
    let key = u16::try_from(info.vkCode).ok()?;
    if info.dwExtraInfo == OWN_INPUT || !Keys::watches(key) {
        return None;
    }
    let held = held_modifiers();
    let (verdict, target) = WATCH.with(|watch| {
        let mut watch = watch.try_borrow_mut().ok()?;
        let watch = watch.as_mut()?;
        Some((watch.keys.decide(key, down, info.time, held), watch.target))
    })?;
    // nothing is borrowed from here on: the mask below enters this hook again
    if let Verdict::Fire(pressed) = verdict {
        // SAFETY: a message without pointers.
        let posted = unsafe {
            PostMessageW(
                Some(hwnd(target)),
                WM_CAPTURE_KEY,
                WPARAM(pressed as usize),
                LPARAM(0),
            )
        };
        if posted.is_err() {
            return None;
        }
        if held.alt || held.win {
            crate::alt_mask::send();
        }
    }
    Some(verdict)
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for WH_KEYBOARD_LL, lParam points to a KBDLLHOOKSTRUCT.
        let info = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(wparam.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let verdict = catch_unwind(AssertUnwindSafe(|| take(info, down)));
        if matches!(verdict, Ok(Some(Verdict::Swallow | Verdict::Fire(_)))) {
            return LRESULT(1);
        }
    }
    // SAFETY: forwarding the unchanged event.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Installs the hook, taking the place of the one there is. What was seen of the keys is
/// forgotten: it may be old.
fn install() -> windows::core::Result<()> {
    // SAFETY: a static procedure; this thread runs a message loop.
    let new = unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0) }?;
    let old = WATCH.with_borrow_mut(|watch| {
        watch.as_mut().and_then(|watch| {
            watch.keys = Keys::default();
            watch.hook.replace(new)
        })
    });
    if let Some(old) = old {
        // SAFETY: installed by this thread; fails harmlessly if Windows removed it.
        let _ = unsafe { UnhookWindowsHookEx(old) };
    }
    Ok(())
}

/// Whether Windows may have dropped the hook without saying so.
fn suspect(message: u32, wparam: usize) -> bool {
    match message {
        WM_WTSSESSION_CHANGE => wparam == WTS_SESSION_UNLOCK as usize,
        WM_POWERBROADCAST => wparam == PBT_APMRESUMEAUTOMATIC as usize,
        WM_DISPLAYCHANGE => true,
        _ => false,
    }
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if suspect(message, w.0) && install().is_err() {
        tracing::warn!("the capture keys could not be taken again");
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
fn run(target: isize, ready: &SyncSender<windows::core::Result<isize>>) {
    WATCH.set(Some(Watch {
        keys: Keys::default(),
        target,
        hook: None,
    }));
    let started = create_window().and_then(|window| {
        install().map(|()| window).inspect_err(|_| {
            // SAFETY: created above on this thread.
            let _ = unsafe { DestroyWindow(window) };
        })
    });
    let window = match started {
        Ok(window) => window,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    // SAFETY: our own window, unregistered below.
    let session = unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) };
    if session.is_err() {
        tracing::warn!("an unlock will not renew the capture keys");
    }
    if ready.send(Ok(window.0 as isize)).is_ok() {
        let mut message = MSG::default();
        // SAFETY: a standard message loop.
        while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
            // SAFETY: the message was filled by GetMessageW.
            unsafe { DispatchMessageW(&message) };
        }
    }
    let hook = WATCH.with_borrow_mut(|watch| watch.as_mut().and_then(|watch| watch.hook.take()));
    // SAFETY: installed, registered and created above on this thread.
    unsafe {
        if let Some(hook) = hook {
            let _ = UnhookWindowsHookEx(hook);
        }
        if session.is_ok() {
            let _ = WTSUnRegisterSessionNotification(window);
        }
        let _ = DestroyWindow(window);
    }
    WATCH.set(None);
}
