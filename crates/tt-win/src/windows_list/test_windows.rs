//! What the window switcher's desktop tests need and `test_support` does not offer: a window
//! group of the test's own, a key tap while modifiers are held, and read-only queries that
//! return handles only.

use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW, IsIconic,
    IsWindowVisible, MSG, PostThreadMessageW, RegisterClassW, SW_MINIMIZE, ShowWindowAsync,
    TranslateMessage, WINDOW_EX_STYLE, WM_QUIT, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW,
    WS_VISIBLE,
};
use windows::core::{PCWSTR, w};

use tt_core::switcher::listed;

use crate::focus::Target;
use crate::handle::{hwnd, wide};
use crate::input::{Modifiers, OWN_INPUT, ensure_released};
use crate::test_support::{DesktopSession, layered_alpha};
use crate::window_style::{Rect, window_rect};

unsafe extern "system" fn procedure(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn create(title: &str, tool: bool, owner: Option<HWND>) -> windows::core::Result<HWND> {
    let title = wide(title);
    let class = w!("TinyToys_TestGroup");
    let ex_style = if tool {
        WS_EX_TOOLWINDOW
    } else {
        WINDOW_EX_STYLE(0)
    };
    // SAFETY: the class name is static, the procedure matches and the title outlives the call.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        CreateWindowExW(
            ex_style,
            class,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            160,
            160,
            480,
            300,
            owner,
            None,
            Some(instance),
            None,
        )
    }
}

/// A main window, a dialog it owns and a tool window, on a thread of their own.
pub struct WindowGroup {
    pub main: isize,
    pub dialog: isize,
    pub tool: isize,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}

impl WindowGroup {
    pub fn open(main: &str, dialog: &str, tool: &str) -> Result<Self, String> {
        let titles = [main.to_owned(), dialog.to_owned(), tool.to_owned()];
        let (made, ready) = mpsc::channel();
        let thread = thread::spawn(move || serve(&titles, &made));
        let (thread_id, [main, dialog, tool]) = ready
            .recv()
            .map_err(|_| "the windows were not made".to_owned())?;
        Ok(Self {
            main,
            dialog,
            tool,
            thread_id,
            thread: Some(thread),
        })
    }
}

fn serve(titles: &[String; 3], made: &mpsc::Sender<(u32, [isize; 3])>) {
    let Ok(main) = create(&titles[0], false, None) else {
        return;
    };
    let (Ok(dialog), Ok(tool)) = (
        create(&titles[1], false, Some(main)),
        create(&titles[2], true, None),
    ) else {
        return;
    };
    let windows = [main, dialog, tool].map(|window| window.0 as isize);
    // SAFETY: no preconditions.
    let thread_id = unsafe { GetCurrentThreadId() };
    if made.send((thread_id, windows)).is_err() {
        return;
    }
    let mut message = MSG::default();
    // SAFETY: a standard message loop; the windows belong to this thread.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        for window in [tool, dialog, main] {
            let _ = DestroyWindow(window);
        }
    }
}

impl Drop for WindowGroup {
    fn drop(&mut self) {
        // SAFETY: posting without pointers.
        let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn key(vk: u16, up: bool) -> INPUT {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OWN_INPUT,
            },
        },
    }
}

/// Presses and releases `vk`, with Shift around it if `shift`, in one call and whatever
/// else is held (see `HeldKeys`). Only while `target` is in front and nobody is there.
pub fn tap(session: &DesktopSession, target: &Target, shift: bool, vk: u16) -> Result<(), String> {
    session.check_user_idle().map_err(|e| e.to_string())?;
    if !target.is_foreground() {
        return Err("test window is not in front".into());
    }
    let mut events = vec![key(vk, false), key(vk, true)];
    if shift {
        events.insert(0, key(0x10, false));
        events.push(key(0x10, true));
    }
    // SAFETY: a valid slice with the matching element size.
    let sent = unsafe { SendInput(&events, size_of::<INPUT>() as i32) };
    if shift {
        ensure_released(Modifiers {
            shift: true,
            ..Modifiers::default()
        });
    }
    (sent as usize == events.len())
        .then_some(())
        .ok_or_else(|| "input was blocked".into())
}

/// Where the user can see the window: visible, not cloaked, not fully transparent and at
/// least partly on a monitor. `None` when they cannot.
pub fn seen_at(window: isize) -> Option<Rect> {
    let handle = hwnd(window);
    // SAFETY: any handle value may be queried.
    let visible = unsafe { IsWindowVisible(handle) }.as_bool();
    if !visible || super::facts::cloaked(handle) || layered_alpha(window) == Some(0) {
        return None;
    }
    let rect = window_rect(window).ok()?;
    let area = RECT {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    };
    // SAFETY: the rectangle lives through the call.
    let monitor = unsafe { MonitorFromRect(&area, MONITOR_DEFAULTTONULL) };
    (!monitor.is_invalid()).then_some(rect)
}

pub fn on_screen(window: isize) -> bool {
    seen_at(window).is_some()
}

pub fn is_minimized(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsIconic(hwnd(window)) }.as_bool()
}

/// Only for a window of the test.
pub fn minimize(window: isize) {
    // SAFETY: a plain window call.
    let _ = unsafe { ShowWindowAsync(hwnd(window), SW_MINIMIZE) };
}

/// The window the switcher takes as the previous one right now.
pub fn previous_window() -> Option<isize> {
    let snapshot = super::read_fast().ok()?;
    let entry = *listed(&snapshot, &[]).get(1)?;
    snapshot.windows.get(entry.target).map(|w| w.window)
}
