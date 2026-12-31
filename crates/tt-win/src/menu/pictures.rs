//! Pictures for the entries of a popup menu that other code builds: the owner window of the
//! menu is subclassed, and each menu gets them as it opens. Windows draws them in the column
//! it also uses for check marks; a checked entry keeps its mark instead.

use std::cell::{Cell, RefCell};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, COLOR_GRAYTEXT, COLOR_MENUTEXT, CreateDIBSection,
    DIB_RGB_COLORS, DeleteObject, GetSysColor, HBITMAP, MONITOR_DEFAULTTONEAREST, MonitorFromPoint,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowExW, GetCursorPos, GetMenuItemCount, GetMenuItemInfoW, GetWindowThreadProcessId,
    HMENU, MENUINFO, MENUITEMINFOW, MFS_CHECKED, MFS_GRAYED, MFT_SEPARATOR, MIIM_BITMAP,
    MIIM_FTYPE, MIIM_STATE, MIIM_STRING, MIM_STYLE, MNS_CHECKORBMP, SetMenuInfo, SetMenuItemInfoW,
    WM_INITMENUPOPUP,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

/// Draws the picture of the entry with this name: `size`×`size` premultiplied BGRA pixels,
/// top row first, in the colour `ink` (red, green, blue). `None` leaves the entry without.
pub type Painter = fn(name: &str, size: u32, ink: [u8; 3]) -> Option<Vec<u8>>;

/// The side of a menu picture at 100 %.
const SIDE: u32 = 16;
const BASE_DPI: u32 = 96;
const SUBCLASS: usize = 0x7474_6d70;
/// Longer names are cut, which only loses their picture.
const NAME: usize = 128;

thread_local! {
    static PAINTER: Cell<Option<Painter>> = const { Cell::new(None) };
    /// The pictures of the menu opened last; a menu does not own them.
    static DRAWN: RefCell<Vec<Picture>> = RefCell::default();
}

struct Picture(HBITMAP);

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: created by `bitmap` and deleted only here.
        let _ = unsafe { DeleteObject(self.0.into()) };
    }
}

/// Gives the menus of the calling thread's window of class `class` their pictures from now
/// on. False when the thread has no such window.
pub fn decorate(class: &str, painter: Painter) -> bool {
    let Some(window) = own_window(class) else {
        return false;
    };
    PAINTER.set(Some(painter));
    // SAFETY: the window belongs to this thread, and `subclass` lives as long as the program.
    // Setting the same procedure and id again only replaces the reference data.
    unsafe { SetWindowSubclass(window, Some(subclass), SUBCLASS, 0) }.as_bool()
}

fn own_window(class: &str) -> Option<HWND> {
    let class = HSTRING::from(class);
    let mut after = None;
    loop {
        // SAFETY: the class name is NUL-terminated and outlives the call.
        let found = unsafe { FindWindowExW(None, after, &class, PCWSTR::null()) }.ok()?;
        // SAFETY: no out pointer is passed.
        if unsafe { GetWindowThreadProcessId(found, None) == GetCurrentThreadId() } {
            return Some(found);
        }
        after = Some(found);
    }
}

unsafe extern "system" fn subclass(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: the arguments are the ones this procedure was called with.
    let result = unsafe { DefSubclassProc(window, message, wparam, lparam) };
    if message == WM_INITMENUPOPUP
        && let Some(painter) = PAINTER.get()
    {
        let menu = HMENU(wparam.0 as *mut _);
        // no unwinding into Windows
        let _ = std::panic::catch_unwind(|| add_pictures(menu, painter, side_at_cursor()));
    }
    result
}

fn side_at_cursor() -> u32 {
    let mut point = POINT::default();
    let (mut dpi, mut dpi_y) = (BASE_DPI, BASE_DPI);
    // SAFETY: all out pointers are valid; MONITOR_DEFAULTTONEAREST always yields a monitor.
    unsafe {
        if GetCursorPos(&mut point).is_ok() {
            let monitor = MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST);
            // on failure the values stay at 100 %
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dpi_y);
        }
    }
    (SIDE * dpi + BASE_DPI / 2) / BASE_DPI
}

fn ink(disabled: bool) -> [u8; 3] {
    let index = if disabled {
        COLOR_GRAYTEXT
    } else {
        COLOR_MENUTEXT
    };
    // SAFETY: the call takes no pointer.
    let color = unsafe { GetSysColor(index) };
    let [red, green, blue, _] = color.to_le_bytes();
    [red, green, blue]
}

/// The text of an entry without its shortcut and access-key marks.
fn name_of(text: &str) -> String {
    let name = text.split('\t').next().unwrap_or_default();
    name.replace("&&", "&")
}

fn add_pictures(menu: HMENU, painter: Painter, side: u32) {
    let style = MENUINFO {
        cbSize: size_of::<MENUINFO>() as u32,
        fMask: MIM_STYLE,
        dwStyle: MNS_CHECKORBMP,
        ..Default::default()
    };
    // SAFETY: `style` says its size; a stale menu handle only makes the call fail.
    if unsafe { SetMenuInfo(menu, &style) }.is_err() {
        return;
    }
    let mut pictures = Vec::new();
    // SAFETY: a stale handle gives -1.
    let count = unsafe { GetMenuItemCount(Some(menu)) };
    for position in 0..u32::try_from(count).unwrap_or(0) {
        let mut text = [0u16; NAME];
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_STRING | MIIM_STATE | MIIM_FTYPE,
            dwTypeData: PWSTR(text.as_mut_ptr()),
            cch: NAME as u32,
            ..Default::default()
        };
        // SAFETY: `info` says its size and `text` holds `cch` units.
        if unsafe { GetMenuItemInfoW(menu, position, true, &mut info) }.is_err() {
            continue;
        }
        if info.fType.contains(MFT_SEPARATOR) || info.fState.contains(MFS_CHECKED) {
            continue;
        }
        let length = (info.cch as usize).min(NAME);
        let name = name_of(&String::from_utf16_lossy(&text[..length]));
        let Some(picture) = painter(&name, side, ink(info.fState.contains(MFS_GRAYED)))
            .and_then(|pixels| bitmap(side, &pixels))
        else {
            continue;
        };
        let change = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_BITMAP,
            hbmpItem: picture.0,
            ..Default::default()
        };
        // SAFETY: `change` says its size; the bitmap is kept in `DRAWN` while the menu shows.
        if unsafe { SetMenuItemInfoW(menu, position, true, &change) }.is_ok() {
            pictures.push(picture);
        }
    }
    DRAWN.set(pictures);
}

/// A 32-bit top-down bitmap with alpha, which themed menus blend.
fn bitmap(side: u32, pixels: &[u8]) -> Option<Picture> {
    let length = (side as usize).checked_mul(side as usize)?.checked_mul(4)?;
    if pixels.len() != length || length == 0 {
        return None;
    }
    let side = i32::try_from(side).ok()?;
    let header = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: side,
            biHeight: -side,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits = std::ptr::null_mut();
    // SAFETY: `header` describes the bitmap and `bits` receives its pixel memory.
    let made = unsafe { CreateDIBSection(None, &header, DIB_RGB_COLORS, &mut bits, None, 0) };
    let picture = Picture(made.ok()?);
    if bits.is_null() {
        return None;
    }
    // SAFETY: the section holds `side` × `side` 32-bit pixels, which is `length` bytes.
    unsafe { std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), length) };
    Some(picture)
}

#[cfg(test)]
mod tests;
