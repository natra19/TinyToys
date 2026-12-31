//! The tray menu, opened the way the taskbar exposes it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tt_win::test_support::{TRAY_WINDOW_CLASS, ask_tray_menu};

use crate::ui::hidden_icons_stuck;
use crate::{Desk, TIMEOUT, Window, tray_icons, wait_for, windows_of};

const MENU_CLASS: &str = "#32768";
/// The tooltip of the app's icon.
const ICON_NAME: &str = "TinyToys";

fn menu_of(pid: u32) -> Option<Window> {
    windows_of(pid)
        .into_iter()
        .find(|window| window.class() == MENU_CLASS)
}

/// Opens the context menu of the process' icon; `None` when it cannot be reached. Icons of
/// killed earlier runs can linger, so every TinyToys icon is tried.
pub fn tray_menu(pid: u32) -> Option<Window> {
    tray_menu_named(pid, &[ICON_NAME.to_owned()])
}

/// [`tray_menu`] for an icon whose tooltip has changed: it is one of `tooltips`.
pub fn tray_menu_named(pid: u32, tooltips: &[String]) -> Option<Window> {
    let start = Instant::now();
    while start.elapsed() < TIMEOUT && !taskbar_stuck(start) {
        for icon in tooltips.iter().flat_map(|name| tray_icons(name)) {
            if !icon.show_context_menu() {
                continue;
            }
            if let Some(menu) = menu_soon(pid) {
                return Some(menu);
            }
        }
    }
    if !taskbar_stuck(start) {
        return None;
    }
    println!("NOT VERIFIED: the tray icon and its tooltip; the menu is asked for directly");
    let mut window = None;
    let _ = winsafe::EnumWindows(|w| {
        let ours = w.GetWindowThreadProcessId().1 == pid;
        if ours && w.GetClassName().is_ok_and(|c| c == TRAY_WINDOW_CLASS) {
            window = Some(w.ptr() as isize);
        }
        window.is_none()
    });
    // a menu that is still closing takes no new one
    (0..5).find_map(|_| ask_tray_menu(window?).then(|| menu_soon(pid))?)
}

/// Opens a tool's window the way the tray leads to it: `Open TinyToys`, the tool's page, its
/// button. False when the tray cannot be reached.
#[track_caller]
pub fn open_tool_from_tray(desk: &Desk, pid: u32, slug: &str, button: &str) -> bool {
    let Some(menu) = tray_menu(pid) else {
        return false;
    };
    menu.item("Open TinyToys").invoke();
    let window = wait_for("the settings window", || {
        windows_of(pid).into_iter().find(|w| w.title() == ICON_NAME)
    });
    window.activate(desk);
    window.click(desk, &format!("nav-{slug}"));
    window.click(desk, button);
    true
}

fn menu_soon(pid: u32) -> Option<Window> {
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(2) {
        if let Some(menu) = menu_of(pid) {
            return Some(menu);
        }
        std::thread::yield_now();
    }
    None
}

/// Whether Explorer's flyout of hidden icons hangs; looked at once an icon has been missing for
/// a while since `start`, and remembered.
fn taskbar_stuck(start: Instant) -> bool {
    static STUCK: AtomicBool = AtomicBool::new(false);
    if !STUCK.load(Ordering::SeqCst) && start.elapsed() > TIMEOUT / 2 && hidden_icons_stuck() {
        STUCK.store(true, Ordering::SeqCst);
    }
    STUCK.load(Ordering::SeqCst)
}

/// Waits for an icon with this tooltip.
#[track_caller]
pub fn wait_tray_icon(what: &str, tooltip: &str) {
    let start = Instant::now();
    while tray_icons(tooltip).is_empty() {
        if taskbar_stuck(start) {
            println!("NOT VERIFIED: {what}");
            return;
        }
        assert!(start.elapsed() < TIMEOUT, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}
