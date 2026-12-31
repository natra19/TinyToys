//! The hidden top-level window that receives hotkeys and system messages.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    PBT_APMRESUMEAUTOMATIC, RegisterClassW, RegisterWindowMessageW, SetWindowLongPtrW,
    WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_DISPLAYCHANGE, WM_ENDSESSION, WM_HOTKEY, WM_NCDESTROY,
    WM_POWERBROADCAST, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_TIMECHANGE, WNDCLASSW,
    WS_OVERLAPPED,
};
use windows::core::{PCWSTR, w};

use crate::capture_keys::CaptureKey;
use crate::handle::wide;

pub(crate) const CLASS_NAME: PCWSTR = w!("TinyToys_System");

/// Posted by the keyboard thread of [`crate::capture_keys`]; `wParam` is the key.
pub(crate) const WM_CAPTURE_KEY: u32 = WM_APP + 1;
/// `MOD_ALT` and `MOD_CONTROL` in the `lParam` of `WM_HOTKEY`.
const HELD_ALT: isize = 1;
const HELD_CTRL: isize = 2;

/// Something Windows told the application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemEvent {
    /// A registered hotkey was pressed; carries its id.
    Hotkey(i32),
    /// A Windows capture key was pressed, see [`SystemWindow::hook_capture_keys`].
    CaptureKey(CaptureKey),
    Resumed,
    TimeChanged,
    DisplayChanged,
    SettingsChanged,
    /// Windows is really ending the session. Save before returning: the process
    /// may be ended right after. (Only a delivery nested in a running callback
    /// is deferred until that callback returns.)
    SessionEnding,
    /// Another start of the application asked this one to show itself.
    SecondInstance,
}

#[derive(Debug, thiserror::Error)]
#[error("system window: {0}")]
pub struct WindowError(#[from] windows::core::Error);

type Callback = Box<dyn FnMut(SystemEvent)>;

struct State {
    queue: RefCell<VecDeque<SystemEvent>>,
    callback: RefCell<Callback>,
    second_instance: u32,
}

impl State {
    /// Delivers in order. A nested message (the callback ran a modal loop) is
    /// queued and delivered by the outer call once the callback returns.
    fn deliver(&self, event: SystemEvent) {
        self.queue.borrow_mut().push_back(event);
        let Ok(mut callback) = self.callback.try_borrow_mut() else {
            return;
        };
        loop {
            let next = self.queue.borrow_mut().pop_front();
            let Some(event) = next else { break };
            if catch_unwind(AssertUnwindSafe(|| callback(event))).is_err() {
                tracing::error!(?event, "system event callback panicked");
            }
        }
    }
}

/// Destroys the window when the last user (window or hotkey) is dropped.
pub(crate) struct WindowHandle {
    pub(crate) hwnd: HWND,
}

impl Drop for WindowHandle {
    fn drop(&mut self) {
        // SAFETY: created on this thread (the type is not Send); WM_CLOSE is
        // ignored, so nothing else destroys it.
        if let Err(error) = unsafe { DestroyWindow(self.hwnd) } {
            tracing::warn!(code = error.code().0, "could not destroy the system window");
        }
    }
}

/// A hidden window on the calling thread. That thread must run a message loop.
pub struct SystemWindow {
    pub(crate) handle: Rc<WindowHandle>,
}

impl SystemWindow {
    /// `instance_key` is the window title a second instance looks for.
    pub fn new(
        instance_key: &str,
        callback: impl FnMut(SystemEvent) + 'static,
    ) -> Result<Self, WindowError> {
        let instance: HINSTANCE = register_class()?;
        let title = wide(instance_key);
        // SAFETY: class registered above; `title` outlives the call.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                CLASS_NAME,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )
        }?;
        let state = Rc::new(State {
            queue: RefCell::default(),
            callback: RefCell::new(Box::new(callback)),
            second_instance: second_instance_message(),
        });
        // SAFETY: the pointer is released in WM_NCDESTROY, the window's last message.
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, Rc::into_raw(state) as isize) };
        Ok(Self {
            handle: Rc::new(WindowHandle { hwnd }),
        })
    }

    /// The window handle value.
    pub fn id(&self) -> isize {
        self.handle.hwnd.0 as isize
    }
}

pub(crate) fn second_instance_message() -> u32 {
    // SAFETY: a NUL-terminated literal.
    unsafe { RegisterWindowMessageW(w!("TinyToys_SecondInstance")) }
}

fn register_class() -> Result<HINSTANCE, WindowError> {
    // SAFETY: asks for this executable's module; no preconditions.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None) }?.into();
    let class = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        ..Default::default()
    };
    // SAFETY: the class struct is complete and its strings are static.
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = windows::core::Error::from_thread();
        if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            return Err(error.into());
        }
    }
    Ok(instance)
}

fn translate(message: u32, wparam: WPARAM, second_instance: u32) -> Option<SystemEvent> {
    match message {
        WM_HOTKEY => i32::try_from(wparam.0).ok().map(SystemEvent::Hotkey),
        WM_POWERBROADCAST if wparam.0 == PBT_APMRESUMEAUTOMATIC as usize => {
            Some(SystemEvent::Resumed)
        }
        WM_CAPTURE_KEY => [CaptureKey::Capture, CaptureKey::Window, CaptureKey::Record]
            .into_iter()
            .find(|key| *key as usize == wparam.0)
            .map(SystemEvent::CaptureKey),
        WM_TIMECHANGE => Some(SystemEvent::TimeChanged),
        WM_DISPLAYCHANGE => Some(SystemEvent::DisplayChanged),
        WM_SETTINGCHANGE => Some(SystemEvent::SettingsChanged),
        // Not WM_QUERYENDSESSION: another program can still cancel the shutdown.
        WM_ENDSESSION if wparam.0 != 0 => Some(SystemEvent::SessionEnding),
        other if other == second_instance && other != 0 => Some(SystemEvent::SecondInstance),
        _ => None,
    }
}

unsafe extern "system" fn wndproc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Any program may post WM_CLOSE to a top-level window; the default would
    // destroy it and with it every hotkey.
    if message == WM_CLOSE {
        return LRESULT(0);
    }
    // Agree to the query and wait for WM_ENDSESSION.
    if message == WM_QUERYENDSESSION {
        return LRESULT(1);
    }
    // SAFETY: the slot holds null or the pointer stored by `SystemWindow::new`.
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const State;
    if !pointer.is_null() {
        if message == WM_NCDESTROY {
            // SAFETY: clears the slot first, then gives back the window's reference.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Rc::from_raw(pointer));
            }
        } else {
            // SAFETY: an extra reference keeps the state alive even if the callback
            // destroys the window.
            let state = unsafe {
                Rc::increment_strong_count(pointer);
                Rc::from_raw(pointer)
            };
            // Alt alone with Shift or nothing: what is left of it must not act by itself
            if message == WM_HOTKEY && lparam.0 & (HELD_ALT | HELD_CTRL) == HELD_ALT {
                crate::alt_mask::send();
            }
            if let Some(event) = translate(message, wparam, state.second_instance) {
                state.deliver(event);
                if message == WM_POWERBROADCAST {
                    return LRESULT(1);
                }
            }
        }
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

#[cfg(test)]
mod tests;
