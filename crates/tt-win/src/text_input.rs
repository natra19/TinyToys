//! Characters outside the Basic Multilingual Plane, such as emoji, in our own windows.
//!
//! Windows delivers one as two `WM_CHAR` messages, a surrogate pair. When a key message sits
//! between the two, as with `SendInput` and `KEYEVENTF_UNICODE`, winit 0.30 turns each half
//! into text on its own, fails, and the character is gone. A window subclass joins such halves
//! and hands the character to the caller instead.

#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::Ime::{
    CPS_COMPLETE, ImmGetContext, ImmNotifyIME, ImmReleaseContext, NI_COMPOSITIONSTR,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallWindowProcW, DefWindowProcW, GWLP_WNDPROC, GetWindowThreadProcessId, MSG, PM_NOREMOVE,
    PeekMessageW, SetWindowLongPtrW, WM_CHAR, WM_KEYFIRST, WM_KEYLAST, WM_NCDESTROY, WNDPROC,
};

use crate::handle::hwnd;

struct State {
    /// The window procedure this one stands in front of.
    previous: Cell<isize>,
    /// The first half, waiting for the second.
    high: Cell<Option<u16>>,
    on_char: Box<dyn Fn(char)>,
}

thread_local! {
    // by window handle. No common-controls subclass calls: asking whether one is installed
    // (`GetWindowSubclass`) is exported by name only to programs whose manifest asks for
    // version 6, and any other program then does not start at all.
    static WINDOWS: RefCell<HashMap<isize, Rc<State>>> = RefCell::default();
}

/// What to do with a `WM_CHAR`.
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// Leave it to the window.
    Pass,
    /// Keep the first half.
    Hold(u16),
    Deliver(char),
}

/// `next_is_char` says that the next keyboard message is a `WM_CHAR` as well.
fn step(held: Option<u16>, unit: u16, next_is_char: bool) -> Step {
    match unit {
        // Halves that follow each other are joined by winit itself.
        0xD800..=0xDBFF if !next_is_char => Step::Hold(unit),
        0xDC00..=0xDFFF => match held.map(|high| char::decode_utf16([high, unit]).next()) {
            Some(Some(Ok(joined))) => Step::Deliver(joined),
            _ => Step::Pass,
        },
        _ => Step::Pass,
    }
}

/// Ends the composition of an input method in `window`, keeping what was composed: the text
/// arrives as ordinary input, at once or on the next turn of the event loop. Without a
/// composition nothing happens. Call it on the window's thread.
pub fn complete_composition(window: isize) {
    // SAFETY: a handle that is no window has no input context, and the context is released on
    // the thread that took it.
    unsafe {
        let context = ImmGetContext(hwnd(window));
        if context.is_invalid() {
            return;
        }
        let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
        let _ = ImmReleaseContext(hwnd(window), context);
    }
}

/// Calls `on_char` with every character of `window` that arrives as two separate halves, until
/// the window is destroyed. Call it on the window's thread; a second call changes nothing.
pub fn join_surrogates(
    window: isize,
    on_char: impl Fn(char) + 'static,
) -> Result<(), windows::core::Error> {
    // SAFETY: both only read; a handle that is no window gives thread 0.
    let own = unsafe { GetWindowThreadProcessId(hwnd(window), None) == GetCurrentThreadId() };
    if !own {
        return Err(ERROR_ACCESS_DENIED.into());
    }
    if WINDOWS.with_borrow(|windows| windows.contains_key(&window)) {
        return Ok(());
    }
    let state = Rc::new(State {
        previous: Cell::new(0),
        high: Cell::new(None),
        on_char: Box::new(on_char),
    });
    WINDOWS.with_borrow_mut(|windows| windows.insert(window, state.clone()));
    let replacement: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT = procedure;
    // SAFETY: a window of this thread, so no message arrives before `previous` is set; the
    // new procedure forwards everything to the old one.
    let previous =
        unsafe { SetWindowLongPtrW(hwnd(window), GWLP_WNDPROC, replacement as usize as isize) };
    if previous == 0 {
        let error = windows::core::Error::from_thread();
        WINDOWS.with_borrow_mut(|windows| windows.remove(&window));
        return Err(error);
    }
    state.previous.set(previous);
    Ok(())
}

fn next_is_char(hwnd: HWND) -> bool {
    let mut next = MSG::default();
    // SAFETY: `next` is writable and the message stays in the queue.
    let found = unsafe {
        PeekMessageW(&mut next, Some(hwnd), WM_KEYFIRST, WM_KEYLAST, PM_NOREMOVE).as_bool()
    };
    found && next.message == WM_CHAR
}

/// True when the message is used up.
fn joined(state: &State, window: HWND, unit: u16) -> bool {
    let next = (0xD800..=0xDBFF).contains(&unit) && next_is_char(window);
    match step(state.high.take(), unit, next) {
        Step::Pass => false,
        Step::Hold(high) => {
            state.high.set(Some(high));
            true
        }
        Step::Deliver(typed) => {
            // a panic must not cross into Windows
            if catch_unwind(AssertUnwindSafe(|| (state.on_char)(typed))).is_err() {
                tracing::error!("a typed character was not delivered");
            }
            true
        }
    }
}

unsafe extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // a clone, so that the state outlives a callback that destroys the window
    let Some(state) = WINDOWS.with_borrow(|windows| windows.get(&(window.0 as isize)).cloned())
    else {
        // SAFETY: passes the message on unchanged.
        return unsafe { DefWindowProcW(window, message, wparam, lparam) };
    };
    if message == WM_CHAR && joined(&state, window, wparam.0 as u16) {
        return LRESULT(0);
    }
    let previous = state.previous.get();
    if message == WM_NCDESTROY {
        WINDOWS.with_borrow_mut(|windows| windows.remove(&(window.0 as isize)));
        // SAFETY: puts back the procedure that was there.
        unsafe { SetWindowLongPtrW(window, GWLP_WNDPROC, previous) };
    }
    // SAFETY: `previous` is the value Windows returned for this window's procedure.
    unsafe {
        let previous = std::mem::transmute::<isize, WNDPROC>(previous);
        CallWindowProcW(previous, window, message, wparam, lparam)
    }
}
