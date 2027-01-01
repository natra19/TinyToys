//! The Acrylic material behind a popup of this process, keeping it drawn while the popup is
//! not the active window, and keeping DWM's caption button off it.

use windows::UI::ViewManagement::UISettings;
use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWM_SYSTEMBACKDROP_TYPE, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW, DWMWA_SYSTEMBACKDROP_TYPE,
    DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWINDOWATTRIBUTE, DwmSetWindowAttribute,
};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetPropW, GetWindowLongPtrW, RemovePropW, STYLESTRUCT, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SendMessageW, SetPropW,
    SetWindowLongPtrW, SetWindowPos, WM_NCACTIVATE, WM_NCDESTROY, WM_STYLECHANGING, WS_SYSMENU,
};
use windows::core::{BOOL, PCWSTR, w};

use crate::handle::hwnd;
use crate::system_colors;

const SUBCLASS_ID: usize = 0x5454_4247;
/// The value of [`HELD`]: whether the window had a system menu to give back.
const HAD_MENU: usize = 2;
const HAD_NONE: usize = 1;
/// Marks a subclassed window. `GetWindowSubclass` cannot tell: a process without a manifest
/// loads a `comctl32` that does not export it by name, and would not start.
const HELD: PCWSTR = w!("TinyToys.Backdrop");

/// Asks DWM for Acrylic behind the window, drawn light or `dark`. True when the window may now
/// be painted translucent: transparency effects are on, high contrast is off and DWM took the
/// call. Otherwise a backdrop set earlier is removed and the window has to stay opaque.
///
/// Call it on the thread of the window, and follow with [`keep_material`] once it is shown.
pub fn apply(window: isize, dark: bool) -> bool {
    // the caption and the material follow this, not the system's mode
    if let Err(error) = set(window, DWMWA_USE_IMMERSIVE_DARK_MODE, &BOOL::from(dark)) {
        tracing::debug!(%error, "dark mode of the backdrop not set");
    }
    let glass = use_glass(transparency_effects(), high_contrast(), || {
        set_type(window, DWMSBT_TRANSIENTWINDOW)
            .inspect_err(|error| tracing::debug!(%error, "no backdrop"))
            .is_ok()
    });
    if !glass && let Err(error) = set_type(window, DWMSBT_NONE) {
        tracing::debug!(%error, "backdrop not removed");
    }
    hold(window, glass);
    glass
}

/// Whether the settings of Windows allow glass at all.
pub fn allowed() -> bool {
    use_glass(transparency_effects(), high_contrast(), || true)
}

/// Draws the material of a window that [`apply`] accepted, also when it is not the active one.
/// Does nothing for any other window.
pub fn keep_material(window: isize) {
    if holds_active(window) {
        // SAFETY: a message without pointers; the subclass passes it on as "active".
        unsafe {
            SendMessageW(
                hwnd(window),
                WM_NCACTIVATE,
                Some(WPARAM(1)),
                Some(LPARAM(0)),
            )
        };
    }
}

/// `set` asks DWM for the material, and is not called when the settings rule it out.
fn use_glass(effects: bool, contrast: bool, set: impl FnOnce() -> bool) -> bool {
    effects && !contrast && set()
}

/// The "Transparency effects" switch of Windows.
pub fn transparency_effects() -> bool {
    UISettings::new()
        .and_then(|settings| settings.AdvancedEffectsEnabled())
        .inspect_err(|error| tracing::debug!(%error, "transparency effects not read"))
        .unwrap_or(false)
}

fn high_contrast() -> bool {
    system_colors::high_contrast()
        .inspect_err(|error| tracing::debug!(%error, "high contrast not read"))
        .unwrap_or(true)
}

fn set<T>(window: isize, name: DWMWINDOWATTRIBUTE, value: &T) -> windows::core::Result<()> {
    // SAFETY: the value is passed with its size; a foreign or stale handle fails.
    unsafe {
        DwmSetWindowAttribute(
            hwnd(window),
            name,
            std::ptr::from_ref(value).cast(),
            size_of::<T>() as u32,
        )
    }
}

fn set_type(window: isize, kind: DWM_SYSTEMBACKDROP_TYPE) -> windows::core::Result<()> {
    set(window, DWMWA_SYSTEMBACKDROP_TYPE, &kind)
}

/// What a window needs while it has the backdrop.
///
/// DWM draws Acrylic as a solid colour under a window that looks inactive. Only the look is
/// changed: the focus moves as usual, and the toolkit learns of its loss from `WM_KILLFOCUS`.
///
/// winit leaves `WS_SYSMENU` on undecorated windows and rewrites it with every style change;
/// DWM can draw its close button for it through the translucent pixels.
unsafe extern "system" fn glass_window(
    window: HWND,
    message: u32,
    mut w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCACTIVATE {
        w = WPARAM(1);
    }
    if message == WM_STYLECHANGING && w.0 as i32 == GWL_STYLE.0 {
        // SAFETY: for this message `lParam` points to a STYLESTRUCT that may be changed.
        let style = unsafe { &mut *(l.0 as *mut STYLESTRUCT) };
        style.styleNew &= !WS_SYSMENU.0;
    }
    if message == WM_NCDESTROY {
        // SAFETY: removing itself and its mark from the window that is going away.
        unsafe {
            let _ = RemovePropW(window, HELD);
            let _ = RemoveWindowSubclass(window, Some(glass_window), SUBCLASS_ID);
        }
    }
    // SAFETY: forwarding the message.
    unsafe { DefSubclassProc(window, message, w, l) }
}

/// Starts or ends what [`glass_window`] does.
fn hold(window: isize, on: bool) {
    let target = hwnd(window);
    if on == holds_active(window) {
        return;
    }
    if on {
        let menu = style(window) & WS_SYSMENU.0 as isize != 0;
        let mark = if menu { HAD_MENU } else { HAD_NONE };
        // SAFETY: the procedure and the name are static and removed by the procedure; the mark
        // is a number, never followed. Both calls fail harmlessly for a window of another
        // thread or a bad handle.
        let held = unsafe {
            SetWindowSubclass(target, Some(glass_window), SUBCLASS_ID, 0).as_bool()
                && SetPropW(target, HELD, Some(HANDLE(mark as *mut _))).is_ok()
        };
        if !held {
            tracing::debug!("the backdrop will turn solid without focus");
        } else if menu {
            // the subclass takes it out of this write as of every later one
            write_style(window, style(window));
        }
    } else {
        // SAFETY: removing what was added above.
        let mark = unsafe {
            let _ = RemoveWindowSubclass(target, Some(glass_window), SUBCLASS_ID);
            RemovePropW(target, HELD)
        };
        if mark.is_ok_and(|mark| mark.0 as usize == HAD_MENU) {
            write_style(window, style(window) | WS_SYSMENU.0 as isize);
        }
    }
}

fn style(window: isize) -> isize {
    // SAFETY: any handle value may be queried.
    unsafe { GetWindowLongPtrW(hwnd(window), GWL_STYLE) }
}

fn write_style(window: isize, style: isize) {
    let target = hwnd(window);
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED;
    // SAFETY: plain style and window calls; a bad handle returns an error.
    let done = unsafe {
        SetWindowLongPtrW(target, GWL_STYLE, style);
        SetWindowPos(target, None, 0, 0, 0, 0, flags)
    };
    if let Err(error) = done {
        tracing::debug!(%error, "window frame not updated");
    }
}

fn holds_active(window: isize) -> bool {
    // SAFETY: only asks; a bad handle answers no.
    !unsafe { GetPropW(hwnd(window), HELD) }.is_invalid()
}

#[cfg(test)]
mod tests;
