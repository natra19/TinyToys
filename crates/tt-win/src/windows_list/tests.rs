//! Read-only: titles, paths and ids of this desktop are never printed.

use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, WINDOW_EX_STYLE, WS_EX_TOOLWINDOW, WS_OVERLAPPED, WS_POPUP,
};
use windows::core::w;

use super::*;
use crate::system_window::SystemWindow;

#[test]
fn a_hidden_window_of_ours_is_read_as_hidden_with_its_owner() {
    let owner = SystemWindow::new("tt-test-list-owner", |_| {}).expect("window");
    // SAFETY: a system class; the window is destroyed below.
    let owned = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            w!("STATIC"),
            w!("tt-test-list-owned"),
            WS_POPUP | WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            Some(hwnd(owner.id())),
            None,
            None,
            None,
        )
    }
    .expect("window");
    for snapshot in [read().expect("list"), read_fast().expect("list")] {
        let found = |id: isize| snapshot.windows.iter().find(|w| w.window == id);
        let child = found(owned.0 as isize).expect("listed raw");
        assert!(!child.visible && child.owner == owner.id() && child.title.is_empty());
        assert!(found(owner.id()).is_some_and(|w| !w.visible && w.owner == 0));
    }
    // SAFETY: created above on this thread.
    unsafe { DestroyWindow(owned) }.expect("destroyed");
}

#[test]
fn shown_windows_have_a_process_and_the_fast_read_leaves_out_the_names() {
    let full = read().expect("list");
    let shown = |w: &&tt_core::switcher::RawWindow| w.visible && !w.cloaked;
    assert!(full.windows.iter().filter(shown).all(|w| w.pid != 0));
    let fast = read_fast().expect("list");
    assert!(
        fast.windows
            .iter()
            .all(|w| w.description.is_none() && w.display_name.is_none() && !w.elevated)
    );
}

#[test]
fn state_tells_ready_from_gone() {
    let window = SystemWindow::new("tt-test-list-state", |_| {}).expect("window");
    let (id, pid) = (window.id(), std::process::id());
    assert_eq!(state(id, pid), WindowState::Ready);
    assert_eq!(state(id, pid + 4), WindowState::Gone);
    drop(window);
    assert_eq!(state(id, pid), WindowState::Gone);
}

#[test]
fn an_exe_icon_comes_at_the_wanted_size_when_the_window_has_none() {
    let window = SystemWindow::new("tt-test-list-icon", |_| {}).expect("window");
    let windir = std::env::var_os("SystemRoot").expect("SystemRoot");
    let exe = std::path::Path::new(&windir).join("explorer.exe");
    let found = icon(window.id(), None, Some(&exe), 48).expect("icon");
    assert_eq!(
        (found.width, found.height, found.rgba.len()),
        (48, 48, 48 * 48 * 4)
    );
}
