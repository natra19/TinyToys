//! The tray menu without the taskbar.

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_CONTEXTMENU};

use crate::handle::hwnd;

/// Class of the hidden window Slint makes for a tray icon.
pub const TRAY_WINDOW_CLASS: &str = "SlintSystemTrayWindow";

/// Sends a tray window of the app under test what the taskbar sends for a right click on its
/// icon (Slint 1.19: message `WM_APP + 1`, icon 1).
pub fn ask_tray_menu(window: isize) -> bool {
    let event = LPARAM(WM_CONTEXTMENU as isize);
    // SAFETY: plain message without pointers; a bad handle returns an error.
    unsafe { PostMessageW(Some(hwnd(window)), WM_APP + 1, WPARAM(1), event) }.is_ok()
}
