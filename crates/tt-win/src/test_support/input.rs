//! Input sent by tests, only to a window that is verified to be in front.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
    VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WindowFromPoint,
};

use super::keys::record_pressed;
use super::session::DesktopSession;
use crate::focus::Target;
use crate::input::{Modifiers, send_chord};
use crate::window_style::Point;

pub(super) fn send(inputs: &[INPUT]) -> Result<(), String> {
    // SAFETY: a valid slice with the matching element size.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    (sent as usize == inputs.len())
        .then_some(())
        .ok_or_else(|| "input was blocked".into())
}

pub(super) fn guard(session: &DesktopSession, target: &Target) -> Result<(), String> {
    session.check_user_idle().map_err(|e| e.to_string())?;
    target
        .is_foreground()
        .then_some(())
        .ok_or_else(|| "test window is not in front".into())
}

/// Sends a chord to `target` after checking it is in front and nobody is there.
pub fn chord(
    session: &DesktopSession,
    target: &Target,
    mods: Modifiers,
    vk: u16,
) -> Result<(), String> {
    guard(session, target)?;
    record_pressed(mods);
    send_chord(mods, vk).map_err(|e| e.to_string())
}

/// Types with `KEYEVENTF_UNICODE`, which input methods leave alone.
pub fn type_text(session: &DesktopSession, target: &Target, text: &str) -> Result<(), String> {
    guard(session, target)?;
    let event = |unit: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs: Vec<INPUT> = text
        .encode_utf16()
        .flat_map(|u| [event(u, KEYBD_EVENT_FLAGS(0)), event(u, KEYEVENTF_KEYUP)])
        .collect();
    send(&inputs)
}

fn mouse(dx: i32, dy: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// A relative move by nothing: counts as input without moving anything.
pub(crate) fn nudge() {
    let _ = send(&[mouse(0, 0, MOUSEEVENTF_MOVE)]);
}

/// Moves the pointer to a physical screen position.
pub fn move_mouse(session: &DesktopSession, to: Point) -> Result<(), String> {
    session.check_user_idle().map_err(|e| e.to_string())?;
    // SAFETY: no preconditions.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    let scale = |value: i32, size: i32| {
        ((i64::from(value) * 65536 + 32768) / i64::from(size.max(1))) as i32
    };
    let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
    send(&[mouse(
        scale(to.x - left, width),
        scale(to.y - top, height),
        flags,
    )])
}

/// Moves to `at` and checks that the window under it is `target`.
fn point_at(session: &DesktopSession, target: &Target, at: Point) -> Result<(), String> {
    move_mouse(session, at)?;
    // SAFETY: any point may be queried.
    let under = unsafe {
        let window = WindowFromPoint(windows::Win32::Foundation::POINT { x: at.x, y: at.y });
        GetAncestor(window, GA_ROOT)
    };
    if under.0 as isize != target.id() {
        return Err("another window covers that point".into());
    }
    Ok(())
}

/// Left click at `at`, only if the window under it is `target`.
pub fn click(session: &DesktopSession, target: &Target, at: Point) -> Result<(), String> {
    point_at(session, target, at)?;
    send(&[
        mouse(0, 0, MOUSEEVENTF_LEFTDOWN),
        mouse(0, 0, MOUSEEVENTF_LEFTUP),
    ])
}

/// The left button held down for a drag; released when dropped, however the test ends.
pub struct HeldButton(());

impl Drop for HeldButton {
    fn drop(&mut self) {
        // no check: a button left down is worse than a release while somebody is there
        let _ = send(&[mouse(0, 0, MOUSEEVENTF_LEFTUP)]);
    }
}

/// Presses the left button at `at`, only if the window under it is `target`.
pub fn hold_button(
    session: &DesktopSession,
    target: &Target,
    at: Point,
) -> Result<HeldButton, String> {
    point_at(session, target, at)?;
    let held = HeldButton(());
    send(&[mouse(0, 0, MOUSEEVENTF_LEFTDOWN)])?;
    Ok(held)
}
