//! What the desktop tests need to look at and to do to their own test windows.

use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateRectRgn, DeleteObject, GetRgnBox, GetWindowRgn, PtInRegion,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, EnumWindows, GA_ROOT, GW_HWNDNEXT,
    GWL_STYLE, GetAncestor, GetClassNameW, GetMessageW, GetWindow, GetWindowRect, IsWindowVisible,
    MSG, PostMessageW, RegisterClassW, SMTO_ABORTIFHUNG, SW_HIDE, SW_MAXIMIZE, SW_MINIMIZE,
    SW_RESTORE, SW_SHOWNA, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
    SendMessageTimeoutW, SetWindowLongPtrW, SetWindowPos, ShowWindowAsync, WINDOW_EX_STYLE,
    WM_CLOSE, WM_KEYDOWN, WM_SETTEXT, WNDCLASSW, WS_CAPTION, WS_OVERLAPPEDWINDOW, WS_POPUP,
    WS_VISIBLE, WindowFromPoint,
};
use windows::core::{BOOL, w};

use super::{Candidate, border, candidate, target};
use crate::handle::{hwnd, wide};
use crate::window_style::{Point, Rect};

static HOOKS: AtomicUsize = AtomicUsize::new(0);

pub(super) fn record_hooks(count: usize) {
    HOOKS.store(count, SeqCst);
}

/// Hooks installed by the most recently changed pins thread.
pub fn hook_count() -> usize {
    HOOKS.load(SeqCst)
}

/// Makes the calling thread read and write physical coordinates.
pub fn dpi_aware() {
    // SAFETY: affects this thread only.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// As `candidate`, for a window that need not be in front.
pub fn describe(window: isize) -> Option<Candidate> {
    candidate::describe(window)
}

unsafe extern "system" fn collect(window: HWND, list: LPARAM) -> BOOL {
    let mut class = [0u16; 64];
    // SAFETY: the buffer is passed with its length.
    let length = unsafe { GetClassNameW(window, &mut class) };
    let class = String::from_utf16_lossy(&class[..length.max(0) as usize]);
    // SAFETY: a static NUL-terminated class name.
    if unsafe { border::CLASS_NAME.to_string() }.is_ok_and(|name| name == class) {
        // SAFETY: `list` is the vector `borders` passes to this enumeration.
        unsafe { (*(list.0 as *mut Vec<isize>)).push(window.0 as isize) };
    }
    true.into()
}

/// The border windows of this process, visible or not.
pub fn borders() -> Vec<isize> {
    let mut found: Vec<isize> = Vec::new();
    let list = LPARAM(&raw mut found as isize);
    // SAFETY: the callback only runs during this call.
    let _ = unsafe { EnumWindows(Some(collect), list) };
    // SAFETY: no preconditions.
    let ours = unsafe { GetCurrentProcessId() };
    found.retain(|&w| target::pid(w) == ours);
    found
}

pub fn visible(window: isize) -> bool {
    // SAFETY: any handle value may be queried.
    unsafe { IsWindowVisible(hwnd(window)) }.as_bool()
}

pub fn exists(window: isize) -> bool {
    target::exists(window)
}

pub fn topmost(window: isize) -> bool {
    target::is_topmost(window)
}

pub fn marked(window: isize) -> bool {
    target::has_mark(window)
}

fn edges(r: RECT) -> Rect {
    Rect {
        x: r.left,
        y: r.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
    }
}

pub fn rect(window: isize) -> Rect {
    let mut r = RECT::default();
    // SAFETY: a valid out pointer.
    let _ = unsafe { GetWindowRect(hwnd(window), &mut r) };
    edges(r)
}

/// The visible frame of a window.
pub fn frame(window: isize) -> Rect {
    target::shape(window).map_or_else(Rect::default, |(shape, _)| shape.frame)
}

/// The DPI of the window's monitor.
pub fn dpi(window: isize) -> u32 {
    target::shape(window).map_or(96, |(_, dpi)| dpi)
}

/// The border's region: its bounds, and whether its middle is part of it.
pub fn region(window: isize) -> (Rect, bool) {
    let mut bounds = RECT::default();
    let size = rect(window);
    // SAFETY: the region is created, filled and deleted here.
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        GetWindowRgn(hwnd(window), region);
        GetRgnBox(region, &mut bounds);
        let middle = PtInRegion(region, size.width / 2, size.height / 2).as_bool();
        let _ = DeleteObject(region.into());
        (edges(bounds), middle)
    }
}

/// True when `above` comes before `below` in the stacking order.
pub fn is_above(above: isize, below: isize) -> bool {
    let mut current = hwnd(above);
    // The bound keeps a changing window list from looping.
    for _ in 0..2000 {
        // SAFETY: any handle value may be queried.
        let Ok(next) = (unsafe { GetWindow(current, GW_HWNDNEXT) }) else {
            return false;
        };
        if next.0 as isize == below {
            return true;
        }
        current = next;
    }
    false
}

/// The top-level window that a click at `at` would reach.
pub fn window_at(at: Point) -> isize {
    // SAFETY: any point may be queried.
    unsafe { GetAncestor(WindowFromPoint(POINT { x: at.x, y: at.y }), GA_ROOT) }.0 as isize
}

fn show(window: isize, command: windows::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
    // SAFETY: a plain window call on a test window.
    let _ = unsafe { ShowWindowAsync(hwnd(window), command) };
}

pub fn minimise(window: isize) {
    show(window, SW_MINIMIZE);
}

pub fn maximise(window: isize) {
    show(window, SW_MAXIMIZE);
}

pub fn restore(window: isize) {
    show(window, SW_RESTORE);
}

pub fn hide(window: isize) {
    show(window, SW_HIDE);
}

pub fn reveal(window: isize) {
    show(window, SW_SHOWNA);
}

pub fn close(window: isize) {
    // SAFETY: a message without pointers.
    let _ = unsafe { PostMessageW(Some(hwnd(window)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// Only for a test window of this repository.
pub fn set_title(window: isize, title: &str) {
    let title = wide(title);
    // SAFETY: WM_SETTEXT is marshalled across processes; the string outlives the call.
    unsafe {
        SendMessageTimeoutW(
            hwnd(window),
            WM_SETTEXT,
            WPARAM(0),
            LPARAM(title.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

/// Makes a test window opened with a slow paste stop handling messages for that long.
pub fn hang(edit: isize) {
    // SAFETY: a message without pointers.
    let _ = unsafe { PostMessageW(Some(hwnd(edit)), WM_KEYDOWN, WPARAM(0x56), LPARAM(0)) };
}

/// The first child of a window: the edit control of a test window.
pub fn child(window: isize) -> isize {
    // SAFETY: any handle value may be queried.
    unsafe {
        GetWindow(
            hwnd(window),
            windows::Win32::UI::WindowsAndMessaging::GW_CHILD,
        )
    }
    .map_or(0, |c| c.0 as isize)
}

/// Places a new border after a window that no longer exists. Returns whether it
/// shows and where.
pub fn place_after_gone_window(area: Rect) -> (bool, Rect) {
    let _ = border::register_class();
    let (Ok(mut border), Ok(gone)) = (border::Border::new(), border::Border::new()) else {
        return (false, Rect::default());
    };
    let after = hwnd(gone.id());
    drop(gone);
    border.put(after, area, SWP_NOACTIVATE | SWP_SHOWWINDOW);
    (visible(border.id()), rect(border.id()))
}

/// Asks a border to close, as `taskkill` without `/F` does to every window.
pub fn close_sent(window: isize) {
    // SAFETY: a message without pointers to a window of this process.
    unsafe {
        SendMessageTimeoutW(
            hwnd(window),
            WM_CLOSE,
            WPARAM(0),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            2000,
            None,
        );
    }
}

/// Turns a test window into a borderless one covering its monitor.
pub fn full_screen(window: isize) {
    let Some((shape, _)) = target::shape(window) else {
        return;
    };
    let m = shape.monitor;
    // SAFETY: plain window calls on a test window that handles its messages.
    unsafe {
        SetWindowLongPtrW(hwnd(window), GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
        let flags = SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER;
        let _ = SetWindowPos(hwnd(window), None, m.x, m.y, m.width, m.height, flags);
    }
}

unsafe extern "system" fn plain_proc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

/// Opens a window and a dialog owned by it, hands both to `ready`, and handles
/// their messages until the process is killed.
pub fn serve_owned_pair(ready: impl FnOnce(isize, isize)) -> windows::core::Result<()> {
    let name = w!("TinyToys_TestOwner");
    // SAFETY: static strings, a complete class struct and a standard message loop.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(plain_proc),
            hInstance: instance,
            lpszClassName: name,
            ..Default::default()
        });
        let open = |style, x, y, owner| {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                name,
                w!("tt-test-owned"),
                style | WS_VISIBLE,
                x,
                y,
                400,
                300,
                owner,
                None,
                Some(instance),
                None,
            )
        };
        let owner = open(WS_OVERLAPPEDWINDOW, 200, 200, None)?;
        let dialog = open(WS_POPUP | WS_CAPTION, 260, 260, Some(owner))?;
        ready(owner.0 as isize, dialog.0 as isize);
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            DispatchMessageW(&message);
        }
    }
    Ok(())
}
