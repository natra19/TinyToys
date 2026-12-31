//! The window procedure. It only records what arrives; the thread's loop acts on it, so
//! that nothing that could panic runs inside the callback.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use tt_core::capture::Point;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::HWINEVENTHOOK;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_MENU, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_DBLCLKS, DefWindowProcW, GW_HWNDNEXT, GetTopWindow, GetWindow, HCURSOR, IDC_ARROW,
    IDC_CROSS, IDC_SIZEALL, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IsWindowVisible,
    LoadCursorW, PostThreadMessageW, SC_KEYMENU, SWP_NOZORDER, SetCursor, WINDOWPOS,
    WM_CAPTURECHANGED, WM_DPICHANGED, WM_ERASEBKGND, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MBUTTONDBLCLK, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_PAINT, WM_RBUTTONDBLCLK, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_SETCURSOR, WM_SYSCOMMAND,
    WM_WINDOWPOSCHANGING,
};
use windows::core::{PCWSTR, w};

use super::input::Raw;
use super::{Button, Cursor, Modifiers, WM_WAKE};
use crate::screen_pick::overlay::{self, Raw as PickRaw};
use crate::window_style::is_topmost;

pub(super) const CLASS_NAME: PCWSTR = w!("TinyToys_CaptureOverlay");

thread_local! {
    static QUEUE: RefCell<VecDeque<(Raw, Modifiers)>> = RefCell::default();
    static CURSOR: Cell<Cursor> = const { Cell::new(Cursor::Cross) };
    /// The caller's windows that stay above the overlay.
    static COMPANIONS: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
}

pub(super) fn take() -> Option<(Raw, Modifiers)> {
    QUEUE.with_borrow_mut(VecDeque::pop_front)
}

fn modifiers() -> Modifiers {
    // SAFETY: no preconditions.
    let down = |key: u16| unsafe { GetKeyState(i32::from(key)) } < 0;
    Modifiers {
        shift: down(VK_SHIFT.0),
        control: down(VK_CONTROL.0),
        alt: down(VK_MENU.0),
    }
}

fn record(raw: Raw) {
    // With the keys held as of the message being handled, not as of the loop's turn.
    QUEUE.with_borrow_mut(|q| q.push_back((raw, modifiers())));
    // Sent messages do not end the wait, so wake the loop.
    // SAFETY: a message without pointers to this thread.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_WAKE, WPARAM(0), LPARAM(0)) };
}

pub(super) fn set_companions(windows: Vec<isize>) {
    COMPANIONS.set(windows);
}

pub(super) fn is_companion(window: isize) -> bool {
    COMPANIONS.with_borrow(|list| list.contains(&window))
}

fn load(cursor: Cursor) -> Option<HCURSOR> {
    let name = match cursor {
        Cursor::Cross => IDC_CROSS,
        Cursor::Arrow => IDC_ARROW,
        Cursor::Move => IDC_SIZEALL,
        Cursor::SizeNorthSouth => IDC_SIZENS,
        Cursor::SizeWestEast => IDC_SIZEWE,
        Cursor::SizeNorthWestSouthEast => IDC_SIZENWSE,
        Cursor::SizeNorthEastSouthWest => IDC_SIZENESW,
    };
    // SAFETY: a system cursor.
    unsafe { LoadCursorW(None, name) }.ok()
}

/// The cursor over the overlay from now on; `apply` also changes it at once.
pub(super) fn set_cursor(cursor: Cursor, apply: bool) {
    CURSOR.set(cursor);
    if apply {
        // SAFETY: a shared system cursor.
        unsafe { SetCursor(load(cursor)) };
    }
}

pub(super) fn register_class() -> windows::core::Result<()> {
    let cursor = load(Cursor::Cross).unwrap_or_default();
    overlay::register(CLASS_NAME, CS_DBLCLKS, cursor, wndproc)
}

/// The lowest visible topmost companion in the stacking order.
fn lowest_companion() -> Option<HWND> {
    COMPANIONS.with_borrow(|list| {
        if list.is_empty() {
            return None;
        }
        // SAFETY: no preconditions.
        let mut current = unsafe { GetTopWindow(None) }.ok();
        let mut lowest = None;
        // The bound keeps a changing window list from looping.
        for _ in 0..500 {
            let Some(window) = current else { break };
            let id = window.0 as isize;
            // A companion that is not topmost would take the overlay down with it.
            // SAFETY: any handle value may be queried.
            if list.contains(&id) && is_topmost(id) && unsafe { IsWindowVisible(window) }.as_bool()
            {
                lowest = Some(window);
            }
            // SAFETY: as above.
            current = unsafe { GetWindow(window, GW_HWNDNEXT) }.ok();
        }
        lowest
    })
}

fn screen_position(window: HWND, l: LPARAM) -> Point {
    let at = overlay::position(window, l);
    Point { x: at.x, y: at.y }
}

fn mouse(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<Raw> {
    let down = |button, clicks| Some(Raw::Down(button, screen_position(window, l), clicks));
    let up = |button| Some(Raw::Up(button, screen_position(window, l)));
    match message {
        WM_MOUSEMOVE => Some(Raw::Moved(screen_position(window, l))),
        WM_LBUTTONDOWN => down(Button::Left, 1),
        WM_RBUTTONDOWN => down(Button::Right, 1),
        WM_MBUTTONDOWN => down(Button::Middle, 1),
        WM_LBUTTONDBLCLK => down(Button::Left, 2),
        WM_RBUTTONDBLCLK => down(Button::Right, 2),
        WM_MBUTTONDBLCLK => down(Button::Middle, 2),
        WM_LBUTTONUP => up(Button::Left),
        WM_RBUTTONUP => up(Button::Right),
        WM_MBUTTONUP => up(Button::Middle),
        // Not when the window that has the mouse takes it again.
        WM_CAPTURECHANGED if l.0 != window.0 as isize => Some(Raw::CaptureLost),
        // The wheel reports screen positions.
        WM_MOUSEWHEEL => Some(Raw::Wheel(
            Point {
                x: i32::from(l.0 as u16 as i16),
                y: i32::from((l.0 >> 16) as u16 as i16),
            },
            i32::from((w.0 >> 16) as u16 as i16),
        )),
        _ => None,
    }
}

/// Keeps moves and the release coming wherever the pointer goes. Called after the event is
/// recorded: releasing sends `WM_CAPTURECHANGED` at once, which must come after it.
fn hold_mouse(window: HWND, raw: Raw, w: WPARAM) {
    /// The left, right and middle bits of the keys held.
    const BUTTONS: usize = 0x01 | 0x02 | 0x10;
    match raw {
        Raw::Down(..) => {
            // SAFETY: our own window on this thread.
            unsafe { SetCapture(window) };
        }
        Raw::Up(..) if w.0 & BUTTONS == 0 => {
            // SAFETY: releases what the press took.
            let _ = unsafe { ReleaseCapture() };
        }
        _ => {}
    }
}

/// Keys, focus, close requests, display and session, as Color Picker reads them.
fn other(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<Raw> {
    Some(match overlay::translate(window, message, w, l)? {
        PickRaw::KeyDown { vk, repeat, .. } => Raw::KeyDown { key: vk, repeat },
        PickRaw::KeyUp(vk) => Raw::KeyUp(vk),
        PickRaw::Deactivated(_) => Raw::FocusMoved,
        PickRaw::Close => Raw::Close,
        PickRaw::DisplayChanged => Raw::DisplayChanged,
        PickRaw::Locked => Raw::Locked,
        PickRaw::MouseMoved
        | PickRaw::ButtonDown(_)
        | PickRaw::ButtonUp(..)
        | PickRaw::CaptureLost
        | PickRaw::Wheel(_) => return None,
    })
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match message {
        WM_ERASEBKGND => return LRESULT(1),
        // The window keeps the size of its monitor.
        WM_DPICHANGED => return LRESULT(0),
        // A press of Alt or F10 alone must not open a system menu.
        WM_SYSCOMMAND if (w.0 & 0xFFF0) == SC_KEYMENU as usize => return LRESULT(0),
        WM_PAINT => {
            overlay::paint(window);
            return LRESULT(0);
        }
        WM_SETCURSOR => {
            // SAFETY: a shared system cursor.
            unsafe { SetCursor(load(CURSOR.get())) };
            return LRESULT(1);
        }
        WM_WINDOWPOSCHANGING => {
            // SAFETY: for this message `l` points to the WINDOWPOS the system reads back.
            let position = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
            // Activating by a click must not bring the overlay above the caller's windows.
            if !position.flags.contains(SWP_NOZORDER)
                && let Some(below) = lowest_companion()
                && below != window
            {
                position.hwndInsertAfter = below;
            }
        }
        _ => {}
    }
    if let Some(raw) = mouse(window, message, w, l) {
        record(raw);
        hold_mouse(window, raw, w);
        return LRESULT(0);
    }
    if let Some(raw) = other(window, message, w, l) {
        record(raw);
        // Not passed on: these would close the window or open its menu.
        use windows::Win32::UI::WindowsAndMessaging::{WM_CLOSE, WM_SYSKEYDOWN, WM_SYSKEYUP};
        if matches!(message, WM_CLOSE | WM_SYSKEYDOWN | WM_SYSKEYUP) {
            return LRESULT(0);
        }
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// The callback of the foreground watcher, delivered on the overlay thread.
pub(super) unsafe extern "system" fn foreground_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    record(Raw::FocusMoved);
}
