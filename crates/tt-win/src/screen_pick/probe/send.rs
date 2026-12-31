//! Input the screen pick tests send: single presses, releases, buttons and the wheel.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MOUSE_EVENT_FLAGS, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

use crate::handle::hwnd;

fn send(input: INPUT) {
    // SAFETY: one complete input with the matching element size.
    let sent = unsafe { SendInput(&[input], size_of::<INPUT>() as i32) };
    assert_eq!(sent, 1, "input was blocked");
}

fn key(vk: u16, up: bool) {
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if up {
        flags |= KEYEVENTF_KEYUP;
    }
    // The arrows of the navigation block.
    if (0x25..=0x28).contains(&vk) {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    send(INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

/// A key that is down; released on drop, also while unwinding. Not for modifiers,
/// which `HeldKeys` holds. The caller checks first that its window is in front.
pub struct Held(u16);

impl Held {
    pub fn press(vk: u16) -> Self {
        key(vk, false);
        Self(vk)
    }

    /// Another press of the held key, as auto-repeat sends it.
    pub fn repeat(&self) {
        key(self.0, false);
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        key(self.0, true);
    }
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) {
    send(INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    });
}

/// Presses or releases a mouse button where the pointer is.
pub fn mouse_button(right: bool, down: bool) {
    let flags = match (right, down) {
        (false, true) => MOUSEEVENTF_LEFTDOWN,
        (false, false) => MOUSEEVENTF_LEFTUP,
        (true, true) => MOUSEEVENTF_RIGHTDOWN,
        (true, false) => MOUSEEVENTF_RIGHTUP,
    };
    mouse(flags, 0);
}

/// Turns the wheel; 120 is one notch away from the user.
pub fn wheel(delta: i32) {
    mouse(MOUSEEVENTF_WHEEL, delta);
}

/// Posts a message without pointers to one window of the test.
pub fn post(window: isize, message: u32, w: usize) -> bool {
    // SAFETY: the caller passes messages that carry no pointer.
    unsafe { PostMessageW(Some(hwnd(window)), message, WPARAM(w), LPARAM(0)) }.is_ok()
}

/// Posts a mouse message with a position of its own, in client coordinates.
pub fn post_mouse(window: isize, message: u32, x: i32, y: i32) -> bool {
    let at = (x as u16 as u32 | (y as u16 as u32) << 16) as i32;
    // SAFETY: the message carries no pointer.
    unsafe { PostMessageW(Some(hwnd(window)), message, WPARAM(0), LPARAM(at as isize)) }.is_ok()
}
