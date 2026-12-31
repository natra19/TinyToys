//! Keeps the Alt and Win of a shortcut from doing what they do on their own.
//!
//! An app that sees Alt go down and up with nothing in between opens its menu bar, the shell
//! opens Start after a lone Win, and Alt+Shift with no other key switches the input language.
//! A shortcut's own key is taken from the app, so a key without a meaning is sent in its place,
//! as PowerToys and AutoHotkey do.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{SC_KEYMENU, WM_NCDESTROY, WM_SYSCOMMAND};

use crate::handle::hwnd;
use crate::input::OWN_INPUT;

/// A virtual key that no keyboard and no program uses.
const NO_KEY: u16 = 0xFF;
const SUBCLASS: usize = 0x5454_4B4D;

/// Presses and releases the key without a meaning. No modifier changes.
pub(crate) fn send() {
    let event = |flags| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(NO_KEY),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: OWN_INPUT,
            },
        },
    };
    let inputs = [event(KEYBD_EVENT_FLAGS(0)), event(KEYEVENTF_KEYUP)];
    // SAFETY: a valid array with the matching element size. A dropped event (an elevated
    // window in front) only means the menu may open.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn no_key_menu(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_SYSCOMMAND && (wparam.0 & 0xFFF0) == SC_KEYMENU as usize {
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: the subclass this procedure was installed as.
        let _ = unsafe { RemoveWindowSubclass(window, Some(no_key_menu), id) };
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefSubclassProc(window, message, wparam, lparam) }
}

/// Stops `window` (of this thread, without a menu bar) from opening its system menu on
/// Alt+Space or F10, so that a shortcut being recorded is only recorded.
pub fn block_key_menu(window: isize) -> bool {
    // SAFETY: the procedure is static and removes itself with the window.
    unsafe { SetWindowSubclass(hwnd(window), Some(no_key_menu), SUBCLASS, 0) }.as_bool()
}
