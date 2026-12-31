//! Keeps a window steady while it is dragged onto a monitor with another scale.
//!
//! winit 0.30 ignores the rectangle `WM_DPICHANGED` suggests: it computes its own and nudges
//! it onto the monitor Windows still counts the window to, which during a drag can be the old
//! one. The move loop puts the window back, the scale flips again, and the window jumps until
//! it is wholly across (winit issue 4600, pull requests 4694 and 4704). This module can go
//! once a winit release with the fix is in use.

use std::cell::Cell;
use std::rc::Rc;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GetPropW, RemovePropW, SWP_NOMOVE, SWP_NOSIZE, SetPropW, WINDOWPOS, WM_DPICHANGED,
    WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_WINDOWPOSCHANGING,
};
use windows::core::{PCWSTR, w};

use crate::handle::hwnd;

const SUBCLASS_ID: usize = 0x5454_4450;
/// Marks a window that has the subclass. `GetWindowSubclass` would answer that too, but the
/// older common controls a test program loads do not export it by name.
const INSTALLED: PCWSTR = w!("TinyToys.DpiDrag");

#[derive(Default)]
struct State {
    /// Between `WM_ENTERSIZEMOVE` and `WM_EXITSIZEMOVE`.
    in_loop: Cell<bool>,
    /// How many `WM_DPICHANGED` are being handled, one inside another.
    changing: Cell<u32>,
    /// The newest suggested rectangle, while one is being handled.
    suggested: Cell<Option<RECT>>,
}

/// The subclass owns one reference to its [`State`] and takes another for as long as it
/// forwards a change, as the window may be destroyed inside that call.
unsafe extern "system" fn follow_suggested(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let state = data as *const State;
    // SAFETY: `data` is the `Rc` given to `SetWindowSubclass`, alive until the subclass is
    // removed below; this reference is our own.
    let state = unsafe {
        Rc::increment_strong_count(state);
        Rc::from_raw(state)
    };
    match message {
        WM_ENTERSIZEMOVE => state.in_loop.set(true),
        WM_EXITSIZEMOVE => state.in_loop.set(false),
        WM_DPICHANGED if state.in_loop.get() => {
            // SAFETY: for this message `lParam` points to the suggested RECT.
            state.suggested.set(Some(unsafe { *(l.0 as *const RECT) }));
            state.changing.set(state.changing.get() + 1);
            // SAFETY: forwarding the message; winit takes the new scale from it.
            let result = unsafe { DefSubclassProc(window, message, w, l) };
            state.changing.set(state.changing.get() - 1);
            // after a nested change the outer one still places the window: the newest holds
            if state.changing.get() == 0 {
                state.suggested.set(None);
            }
            return result;
        }
        WM_WINDOWPOSCHANGING => {
            if let Some(rect) = state.suggested.get() {
                // SAFETY: for this message `lParam` points to a WINDOWPOS that may be changed.
                let place = unsafe { &mut *(l.0 as *mut WINDOWPOS) };
                if !place.flags.contains(SWP_NOMOVE) {
                    (place.x, place.y) = (rect.left, rect.top);
                }
                if !place.flags.contains(SWP_NOSIZE) {
                    (place.cx, place.cy) = (rect.right - rect.left, rect.bottom - rect.top);
                }
            }
        }
        WM_NCDESTROY => {
            // SAFETY: removing itself from the window that is going away, then releasing the
            // reference it owned, only if it was still installed.
            unsafe {
                let _ = RemovePropW(window, INSTALLED);
                if RemoveWindowSubclass(window, Some(follow_suggested), SUBCLASS_ID).as_bool() {
                    Rc::decrement_strong_count(data as *const State);
                }
            }
        }
        _ => {}
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// While the user drags the window, a change of scale puts it where Windows suggests; at
/// other times nothing differs. Call it on the window's own thread, once the native window
/// exists; calling it again does nothing. It lasts as long as the window.
pub fn keep_steady_when_dragged(window: isize) {
    let target = hwnd(window);
    // SAFETY: only asks; a bad handle answers no.
    if !unsafe { GetPropW(target, INSTALLED) }.is_invalid() {
        return;
    }
    let state = Rc::into_raw(Rc::new(State::default()));
    // SAFETY: the procedure is static; `state` stays alive until it removes itself. A window
    // of another thread or a bad handle is refused.
    let installed = unsafe {
        SetWindowSubclass(target, Some(follow_suggested), SUBCLASS_ID, state as usize).as_bool()
    };
    if installed {
        // SAFETY: a static name; the value is a mark, never followed.
        let marked = unsafe { SetPropW(target, INSTALLED, Some(HANDLE(std::ptr::dangling_mut()))) };
        if let Err(error) = marked {
            tracing::debug!(code = error.code().0, "a window was not marked");
        }
    } else {
        // SAFETY: nobody else got the pointer.
        drop(unsafe { Rc::from_raw(state) });
        tracing::warn!("a window may jump when dragged between monitors of different scale");
    }
}

#[cfg(test)]
mod tests;
