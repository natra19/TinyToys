//! Taking the keyboard for a popup of ours while the Start menu or another shell flyout is
//! open. A foreground window and an unobstructed one are separate requirements: shell
//! flyouts can out-rank HWND_TOPMOST.
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GUI_INMENUMODE, GUI_POPUPMENUMODE, GUITHREADINFO, GW_HWNDPREV, GetAncestor,
    GetGUIThreadInfo, GetWindow, GetWindowThreadProcessId, IsWindowVisible, PostMessageW,
    SetForegroundWindow, WM_CANCELMODE, WM_KEYDOWN, WM_KEYUP,
};

use crate::focus::Target;
use crate::handle::hwnd;
use crate::{grab, process};

#[cfg(test)]
mod tests;

const RETRIES_MS: [u64; 6] = [0, 20, 55, 110, 200, 350];

fn retry(
    transient: bool,
    mut focus: impl FnMut(bool) -> bool,
    mut covered: impl FnMut() -> bool,
    mut wait_until: impl FnMut(Duration),
) -> bool {
    // Try the existing thread-input fallback once. Give the shell time to
    // leave its modal loop first, without delaying an ordinary launch.
    let fallback_at = if transient { 55 } else { 0 };
    let mut focused = false;
    for ms in RETRIES_MS {
        if ms != 0 {
            wait_until(Duration::from_millis(ms));
        }
        focused = focus(ms == fallback_at);
        // Only a surface that was asked to leave is waited for. A toast or another shell
        // window that stays above must not delay or prevent the popup.
        if focused && !(transient && covered()) {
            return true;
        }
    }
    // With the keyboard, Esc works: better partly covered than not there.
    focused
}

/// Takes the keyboard for our window `id`, dismissing the shell surface or menu that is in
/// front. `previous` is the window that was in front; it is cleared when it was a shell
/// surface, which is not to be given the focus back. `false` when the keyboard did not come.
/// Waits on the calling thread (under a second) only when such a surface is open.
pub fn take(id: isize, previous: &mut Option<Target>) -> bool {
    let Some(overlay) = Target::from_window(id) else {
        return false;
    };
    let menu = previous.as_ref().and_then(menu_owner);
    let shell = previous.filter(is_shell);
    if shell.is_some() {
        // Let Windows choose the next application when the overlay is destroyed.
        *previous = None;
    }
    if let Some(owner) = menu {
        post(owner, WM_CANCELMODE, 0, 0);
    } else if let Some(surface) = shell {
        dismiss(surface);
    }
    let start = Instant::now();
    retry(
        menu.is_some() || shell.is_some(),
        |fallback| {
            if !overlay.is_foreground() {
                if fallback {
                    // Preserve the regular path, including elevated targets.
                    let _ = overlay.activate();
                } else {
                    // SAFETY: our own live overlay. Verify the actual foreground below.
                    let _ = unsafe { SetForegroundWindow(hwnd(id)) };
                }
            }
            overlay.is_foreground()
        },
        || covered(hwnd(id)) || menu.is_some_and(in_menu),
        |at| std::thread::sleep(at.saturating_sub(start.elapsed())),
    )
}

fn thread_info(window: HWND) -> Option<GUITHREADINFO> {
    let mut info = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: query only, valid output buffer. Never substitute the foreground thread.
    unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        if thread == 0 {
            return None;
        }
        GetGUIThreadInfo(thread, &mut info).ok()?;
    }
    Some(info)
}

fn in_menu(window: HWND) -> bool {
    thread_info(window)
        .is_some_and(|info| info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0)
}

fn menu_owner(front: &Target) -> Option<HWND> {
    let owner = thread_info(hwnd(front.id()))?.hwndMenuOwner;
    (!owner.is_invalid() && in_menu(owner) && front.is_foreground() && !front.is_above_us())
        .then_some(owner)
}

fn post(window: HWND, message: u32, key: usize, data: isize) {
    // SAFETY: scalar messages to an explicit HWND only. No global input state changes.
    if let Err(error) = unsafe { PostMessageW(Some(window), message, WPARAM(key), LPARAM(data)) } {
        tracing::debug!(code = error.code().0, "shell dismissal message refused");
    }
}

fn dismiss(surface: Target) {
    let root = hwnd(surface.id());
    let Some(info) = thread_info(root) else {
        return;
    };
    // SAFETY: query only. A focus child must belong to this exact shell window.
    let child = unsafe { GetAncestor(info.hwndFocus, GA_ROOT) };
    let target = if child == root { info.hwndFocus } else { root };
    if !surface.is_valid()
        || surface.is_above_us()
        || !surface.is_foreground()
        || !Target::from_window(target.0 as isize).is_some_and(|t| t.pid() == surface.pid())
    {
        return;
    }
    // Escape, scan code 1, repeat count 1. No SendInput: even if focus changes
    // between these posts neither message can follow it to the next app.
    post(target, WM_KEYDOWN, 0x1b, 0x0001_0001);
    post(target, WM_KEYUP, 0x1b, 0xc001_0001u32 as isize);
}

/// Whether the window is the Start menu or another flyout of the shell.
pub fn is_shell(target: &Target) -> bool {
    let class = target.class_name();
    let Some(path) = grab::exe_path(target.pid()) else {
        return false;
    };
    let Some(root) = process::windows_directory() else {
        return false;
    };
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    shell_class(&class, &relative.to_string_lossy().to_ascii_lowercase())
}

fn shell_class(class: &str, relative: &str) -> bool {
    if relative == "explorer.exe" {
        return matches!(
            class,
            "NotifyIconOverflowWindow"
                | "TopLevelWindowForOverflowXamlIsland"
                | "MultitaskingViewFrame"
                | "TaskSwitcherWnd"
                | "XamlExplorerHostIslandWindow"
        );
    }
    if relative == r"system32\shellhost.exe" {
        return matches!(
            class,
            "ControlCenterWindow" | "NotificationCenterWindow" | "XamlExplorerHostIslandWindow"
        );
    }
    let Some(rest) = relative.strip_prefix("systemapps\\") else {
        return false;
    };
    let Some((_, exe)) = rest.split_once('\\') else {
        return false;
    };
    matches!(
        exe,
        "startmenuexperiencehost.exe"
            | "searchhost.exe"
            | "searchapp.exe"
            | "searchui.exe"
            | "shellexperiencehost.exe"
            | "shellhost.exe"
    ) && matches!(
        class,
        "Windows.UI.Core.CoreWindow"
            | "XamlExplorerHostIslandWindow"
            | "ControlCenterWindow"
            | "NotificationCenterWindow"
            | "MultitaskingViewFrame"
    )
}

fn covered(mut window: HWND) -> bool {
    // Bound the walk even if the stacking order changes under us.
    for _ in 0..256 {
        // SAFETY: read-only queries. The top window has no predecessor.
        unsafe {
            let Ok(above) = GetWindow(window, GW_HWNDPREV) else {
                return false;
            };
            window = above;
            if !IsWindowVisible(window).as_bool() || grab::cloaked(window) {
                continue;
            }
        }
        if let Some(other) = Target::from_window(window.0 as isize)
            && (other.class_name() == "#32768" || is_shell(&other))
        {
            return true;
        }
    }
    true
}
