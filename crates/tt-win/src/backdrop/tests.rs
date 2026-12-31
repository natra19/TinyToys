use std::cell::Cell;

use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, SetWindowLongPtrW, WM_NCACTIVATE, WM_NCDESTROY, WS_CAPTION, WS_SYSMENU,
};

use super::*;
use crate::system_window::SystemWindow;

thread_local! {
    /// The `wParam` of the last `WM_NCACTIVATE` that got past the backdrop's subclass.
    static PASSED: Cell<Option<usize>> = const { Cell::new(None) };
}

const PROBE_ID: usize = 0x5454_5052;

unsafe extern "system" fn probe(
    window: HWND,
    message: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCACTIVATE {
        PASSED.set(Some(w.0));
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself from the window that is going away.
        let _ = unsafe { RemoveWindowSubclass(window, Some(probe), PROBE_ID) };
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// A hidden window whose probe is installed first, so that it is called after the backdrop's.
fn probed(name: &str) -> SystemWindow {
    let window = SystemWindow::new(name, |_| {}).expect("window");
    // SAFETY: a window of this thread and a static procedure that removes itself.
    let done = unsafe { SetWindowSubclass(hwnd(window.id()), Some(probe), PROBE_ID, 0) };
    assert!(done.as_bool());
    window
}

/// What arrives when the window is told that it is no longer active.
fn deactivate(window: isize) -> Option<usize> {
    PASSED.set(None);
    // SAFETY: a message without pointers to a window of this test.
    unsafe {
        SendMessageW(
            hwnd(window),
            WM_NCACTIVATE,
            Some(WPARAM(0)),
            Some(LPARAM(0)),
        )
    };
    PASSED.get()
}

#[test]
fn glass_needs_effects_no_high_contrast_and_a_backdrop() {
    assert!(use_glass(true, false, || true));
    assert!(!use_glass(true, false, || false));
    assert!(!use_glass(false, false, || panic!("not asked")));
    assert!(!use_glass(true, true, || panic!("not asked")));
}

#[test]
fn a_window_that_does_not_exist_stays_opaque() {
    assert!(!apply(0, false));
    assert!(!holds_active(0));
    keep_material(0);
}

#[test]
fn while_held_a_window_is_never_told_that_it_is_inactive() {
    let window = probed("tt-test-backdrop-hold");
    let id = window.id();
    assert_eq!(deactivate(id), Some(0));
    hold(id, true);
    assert!(holds_active(id));
    assert_eq!(deactivate(id), Some(1));
    PASSED.set(None);
    keep_material(id);
    assert_eq!(PASSED.get(), Some(1));
    hold(id, false);
    assert!(!holds_active(id));
    assert_eq!(deactivate(id), Some(0));
    PASSED.set(None);
    keep_material(id);
    assert_eq!(PASSED.get(), None);
}

#[test]
fn a_window_is_held_only_while_it_has_the_backdrop() {
    let window = SystemWindow::new("tt-test-backdrop", |_| {}).expect("window");
    let id = window.id();
    // the answer depends on the settings and the Windows of this machine
    assert_eq!(apply(id, true), holds_active(id));
}

/// A whole new style, as winit writes it from its own flags.
fn rewrite(window: isize, bits: u32) {
    // SAFETY: a window of this test.
    unsafe { SetWindowLongPtrW(hwnd(window), GWL_STYLE, bits as isize) };
}

fn has(window: isize, bits: u32) -> bool {
    style(window) as u32 & bits == bits
}

#[test]
fn while_held_a_window_has_no_system_menu_but_keeps_its_caption() {
    let window = SystemWindow::new("tt-test-backdrop-menu", |_| {}).expect("window");
    let id = window.id();
    let winit = WS_CAPTION.0 | WS_SYSMENU.0;
    rewrite(id, winit);
    hold(id, true);
    assert!(!has(id, WS_SYSMENU.0) && has(id, WS_CAPTION.0));
    rewrite(id, winit);
    assert!(!has(id, WS_SYSMENU.0) && has(id, WS_CAPTION.0));
    // a second yes must not forget what there is to give back
    hold(id, true);
    hold(id, false);
    assert!(has(id, winit));
}

#[test]
fn a_window_without_a_system_menu_does_not_get_one() {
    let window = SystemWindow::new("tt-test-backdrop-no-menu", |_| {}).expect("window");
    let id = window.id();
    rewrite(id, WS_CAPTION.0);
    hold(id, true);
    hold(id, false);
    assert!(!has(id, WS_SYSMENU.0));
}
