use std::cell::{Cell, RefCell};

use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, SET_WINDOW_POS_FLAGS, SWP_NOACTIVATE, SWP_NOZORDER, SendMessageW, SetWindowPos,
};

use super::*;
use crate::system_window::SystemWindow;
use crate::window_style::{Rect, window_rect};

const TOOLKIT_ID: usize = 0x5454_5453;

/// What the stand-in for winit does when the scale changes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Toolkit {
    /// Places the window by its own reckoning.
    #[default]
    Places,
    /// First changes the scale once more, as a move across a corner can.
    ChangesAgain,
    /// Asks for a size only, as winit does when the toolkit requests one.
    OnlySizes,
    /// Asks for a place only.
    OnlyMoves,
    /// Destroys the window.
    Destroys,
}

const BEFORE: Rect = rect(100, 100, 400, 300);
const OWN: Rect = rect(700, 500, 320, 240);
const SUGGESTED: Rect = rect(200, 150, 500, 375);
const SECOND: Rect = rect(220, 170, 400, 300);

thread_local! {
    static TOOLKIT: Cell<Toolkit> = const { Cell::new(Toolkit::Places) };
    static SEEN: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
}

const fn rect(x: i32, y: i32, width: i32, height: i32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

fn place(window: HWND, to: Rect) {
    place_with(window, to, SET_WINDOW_POS_FLAGS(0));
}

fn place_with(window: HWND, to: Rect, more: SET_WINDOW_POS_FLAGS) {
    let flags = SWP_NOZORDER | SWP_NOACTIVATE | more;
    // SAFETY: a window of this test.
    unsafe { SetWindowPos(window, None, to.x, to.y, to.width, to.height, flags) }.expect("place");
}

unsafe extern "system" fn toolkit(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_DPICHANGED {
        let now = TOOLKIT.replace(Toolkit::Places);
        match now {
            Toolkit::Places => place(window, OWN),
            Toolkit::OnlySizes => place_with(window, OWN, SWP_NOMOVE),
            Toolkit::OnlyMoves => place_with(window, OWN, SWP_NOSIZE),
            Toolkit::ChangesAgain => {
                change_scale(window.0 as isize, SECOND);
                place(window, OWN);
            }
            Toolkit::Destroys => {
                // SAFETY: a window of this thread.
                unsafe { DestroyWindow(window) }.expect("destroy");
                return LRESULT(0);
            }
        }
        SEEN.with_borrow_mut(|seen| seen.push(window_rect(window.0 as isize).expect("rect")));
        return LRESULT(0);
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself from the window that is going away.
        let _ = unsafe { RemoveWindowSubclass(window, Some(toolkit), TOOLKIT_ID) };
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// A hidden window with the stand-in installed first, so that it runs after the fix.
fn window(name: &str) -> SystemWindow {
    let window = SystemWindow::new(name, |_| {}).expect("window");
    let id = window.id();
    // SAFETY: a window of this thread and a static procedure that removes itself.
    let done = unsafe { SetWindowSubclass(hwnd(id), Some(toolkit), TOOLKIT_ID, 0) };
    assert!(done.as_bool());
    keep_steady_when_dragged(id);
    place(hwnd(id), BEFORE);
    SEEN.with_borrow_mut(Vec::clear);
    window
}

fn send(window: isize, message: u32) {
    // SAFETY: a message without pointers to a window of this test.
    unsafe { SendMessageW(hwnd(window), message, None, None) };
}

fn change_scale(window: isize, to: Rect) {
    let suggested = RECT {
        left: to.x,
        top: to.y,
        right: to.x + to.width,
        bottom: to.y + to.height,
    };
    // SAFETY: the RECT outlives the synchronous call.
    unsafe {
        SendMessageW(
            hwnd(window),
            WM_DPICHANGED,
            Some(WPARAM(120 | (120 << 16))),
            Some(LPARAM(&raw const suggested as isize)),
        )
    };
}

fn at(window: isize) -> Rect {
    window_rect(window).expect("rect")
}

#[test]
fn during_a_drag_the_window_goes_where_windows_suggests() {
    let window = window("tt-test-dpi-drag");
    let id = window.id();
    send(id, WM_ENTERSIZEMOVE);
    change_scale(id, SUGGESTED);
    assert_eq!(at(id), SUGGESTED);
    // later moves are untouched
    place(hwnd(id), OWN);
    assert_eq!(at(id), OWN);
}

#[test]
fn outside_a_drag_the_toolkit_places_the_window() {
    let window = window("tt-test-dpi-still");
    let id = window.id();
    change_scale(id, SUGGESTED);
    assert_eq!(at(id), OWN);
    send(id, WM_ENTERSIZEMOVE);
    send(id, WM_EXITSIZEMOVE);
    place(hwnd(id), BEFORE);
    change_scale(id, SUGGESTED);
    assert_eq!(at(id), OWN);
}

#[test]
fn a_call_that_only_sizes_or_only_moves_keeps_the_other() {
    let window = window("tt-test-dpi-flags");
    let id = window.id();
    send(id, WM_ENTERSIZEMOVE);
    TOOLKIT.set(Toolkit::OnlySizes);
    change_scale(id, SUGGESTED);
    let sized = rect(BEFORE.x, BEFORE.y, SUGGESTED.width, SUGGESTED.height);
    assert_eq!(SEEN.with_borrow(Vec::clone), [sized]);

    SEEN.with_borrow_mut(Vec::clear);
    place(hwnd(id), BEFORE);
    TOOLKIT.set(Toolkit::OnlyMoves);
    change_scale(id, SUGGESTED);
    let moved = rect(SUGGESTED.x, SUGGESTED.y, BEFORE.width, BEFORE.height);
    assert_eq!(SEEN.with_borrow(Vec::clone), [moved]);
}

#[test]
fn a_change_inside_a_change_wins() {
    let window = window("tt-test-dpi-nested");
    let id = window.id();
    send(id, WM_ENTERSIZEMOVE);
    TOOLKIT.set(Toolkit::ChangesAgain);
    change_scale(id, SUGGESTED);
    assert_eq!(SEEN.with_borrow(Vec::clone), [SECOND, SECOND]);
    place(hwnd(id), OWN);
    assert_eq!(at(id), OWN);
}

#[test]
fn installing_twice_and_destroying_during_a_change_are_harmless() {
    let window = window("tt-test-dpi-twice");
    let id = window.id();
    keep_steady_when_dragged(id);
    send(id, WM_ENTERSIZEMOVE);
    TOOLKIT.set(Toolkit::Destroys);
    change_scale(id, SUGGESTED);
    assert!(window_rect(id).is_err());
    // a window that is gone is refused
    keep_steady_when_dragged(id);
}
