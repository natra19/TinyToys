//! The window that shows one picture. Its procedure only records what arrives; the
//! worker acts on it, so that nothing that could panic runs inside the callback.

use std::cell::RefCell;
use std::collections::VecDeque;

use windows::Win32::Foundation::{
    ERROR_CLASS_ALREADY_EXISTS, HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, ClientToScreen, EndPaint, HDC, PAINTSTRUCT, SRCCOPY,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{
    NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, HCURSOR,
    IDC_CROSS, LoadCursorW, PostThreadMessageW, RegisterClassW, SC_KEYMENU, SW_SHOWNA,
    SetWindowLongPtrW, ShowWindow, WA_INACTIVE, WM_ACTIVATE, WM_CAPTURECHANGED, WM_CLOSE,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ERASEBKGND, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT, WM_RBUTTONDOWN, WM_RBUTTONUP,
    WM_SYSCOMMAND, WM_SYSKEYDOWN, WM_SYSKEYUP, WM_WTSSESSION_CHANGE, WNDCLASS_STYLES, WNDCLASSW,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WTS_SESSION_LOCK,
};
use windows::core::{BOOL, PCWSTR, w};

use super::WM_WAKE;
use crate::frozen::Shot;
use crate::window_style::{Point, Rect};

pub(super) const CLASS_NAME: PCWSTR = w!("TinyToys_ScreenPick");

/// One thing that happened to an overlay.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Raw {
    MouseMoved,
    ButtonDown(Button),
    /// With the screen position of the release, which the cursor may have left.
    ButtonUp(Button, Point),
    /// The system took the mouse capture away.
    CaptureLost,
    Wheel(i32),
    KeyDown {
        vk: u16,
        repeat: bool,
        alt: bool,
    },
    KeyUp(u16),
    /// Another window is being activated in place of one of ours; carries it.
    Deactivated(isize),
    Close,
    DisplayChanged,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Left,
    Right,
}

thread_local! {
    static QUEUE: RefCell<VecDeque<Raw>> = RefCell::default();
}

pub(super) fn take() -> Option<Raw> {
    QUEUE.with_borrow_mut(VecDeque::pop_front)
}

fn record(raw: Raw) {
    QUEUE.with_borrow_mut(|q| q.push_back(raw));
    // Sent messages do not make GetMessageW return, so wake the loop.
    // SAFETY: a message without pointers to this thread.
    let _ = unsafe { PostThreadMessageW(GetCurrentThreadId(), WM_WAKE, WPARAM(0), LPARAM(0)) };
}

/// The screen position of a mouse message. Client coordinates are signed: with the
/// mouse captured they may lie outside the window.
pub(crate) fn position(window: HWND, l: LPARAM) -> Point {
    let mut at = POINT {
        x: i32::from(l.0 as u16 as i16),
        y: i32::from((l.0 >> 16) as u16 as i16),
    };
    // SAFETY: `at` is a valid in and out pointer; a popup's window is its client area.
    let _ = unsafe { ClientToScreen(window, &mut at) };
    Point { x: at.x, y: at.y }
}

pub(crate) fn translate(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> Option<Raw> {
    let key = w.0 as u16;
    Some(match message {
        WM_MOUSEMOVE => Raw::MouseMoved,
        WM_LBUTTONDOWN => Raw::ButtonDown(Button::Left),
        WM_RBUTTONDOWN => Raw::ButtonDown(Button::Right),
        WM_LBUTTONUP => Raw::ButtonUp(Button::Left, position(window, l)),
        WM_RBUTTONUP => Raw::ButtonUp(Button::Right, position(window, l)),
        WM_CAPTURECHANGED if l.0 == 0 => Raw::CaptureLost,
        WM_MOUSEWHEEL => Raw::Wheel(i32::from((w.0 >> 16) as u16 as i16)),
        WM_KEYDOWN | WM_SYSKEYDOWN => Raw::KeyDown {
            vk: key,
            repeat: l.0 & (1 << 30) != 0,
            alt: message == WM_SYSKEYDOWN,
        },
        WM_KEYUP | WM_SYSKEYUP => Raw::KeyUp(key),
        WM_ACTIVATE if (w.0 & 0xFFFF) as u32 == WA_INACTIVE => Raw::Deactivated(l.0),
        WM_CLOSE => Raw::Close,
        WM_DISPLAYCHANGE => Raw::DisplayChanged,
        WM_WTSSESSION_CHANGE if w.0 == WTS_SESSION_LOCK as usize => Raw::Locked,
        _ => return None,
    })
}

unsafe extern "system" fn wndproc(window: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_ERASEBKGND {
        return LRESULT(1);
    }
    if message == WM_PAINT {
        paint(window);
        return LRESULT(0);
    }
    // A press of Alt or F10 alone must not open a system menu.
    if message == WM_SYSCOMMAND && (w.0 & 0xFFF0) == SC_KEYMENU as usize {
        return LRESULT(0);
    }
    // The window keeps the size of its monitor.
    if message == WM_DPICHANGED {
        return LRESULT(0);
    }
    if let Some(raw) = translate(window, message, w, l) {
        record(raw);
        // Not passed on: these would close the window, open menus or raise a
        // context menu.
        if matches!(
            message,
            WM_CLOSE | WM_SYSKEYDOWN | WM_SYSKEYUP | WM_RBUTTONUP
        ) {
            return LRESULT(0);
        }
    }
    // SAFETY: forwarding the unchanged message.
    unsafe { DefWindowProcW(window, message, w, l) }
}

pub(crate) fn paint(window: HWND) {
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: the stored value is null or the memory DC of this window's `Shot`,
    // which outlives the window. Nothing here can panic.
    unsafe {
        let source = HDC(GetWindowLongPtrW(window, GWLP_USERDATA) as *mut _);
        let target = BeginPaint(window, &mut paint);
        let area = paint.rcPaint;
        if !source.is_invalid() {
            let (width, height) = (area.right - area.left, area.bottom - area.top);
            let _ = BitBlt(
                target,
                area.left,
                area.top,
                width,
                height,
                Some(source),
                area.left,
                area.top,
                SRCCOPY,
            );
        }
        let _ = EndPaint(window, &paint);
    }
}

pub(super) fn register_class() -> windows::core::Result<()> {
    // SAFETY: a system cursor.
    let cursor = unsafe { LoadCursorW(None, IDC_CROSS)? };
    register(CLASS_NAME, WNDCLASS_STYLES::default(), cursor, wndproc)
}

/// Registers a window class of this executable; one that exists already is kept.
pub(crate) fn register(
    name: PCWSTR,
    style: WNDCLASS_STYLES,
    cursor: HCURSOR,
    procedure: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
) -> windows::core::Result<()> {
    // SAFETY: asks for this executable's module.
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
    let class = WNDCLASSW {
        style,
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        hCursor: cursor,
        lpszClassName: name,
        ..Default::default()
    };
    // SAFETY: the class struct is complete and its strings are static.
    if unsafe { RegisterClassW(&class) } == 0 {
        let error = windows::core::Error::from_thread();
        if error.code() != ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
            return Err(error);
        }
    }
    Ok(())
}

/// A borderless topmost tool window covering `area`, hidden and without opening
/// animation. The class must be registered.
pub(crate) fn create_popup(class: PCWSTR, area: Rect) -> windows::core::Result<HWND> {
    // SAFETY: no parameters are retained.
    let window = unsafe {
        let instance = GetModuleHandleW(None)?.into();
        CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            class,
            None,
            WS_POPUP,
            area.x,
            area.y,
            area.width,
            area.height,
            None,
            None,
            Some(instance),
            None,
        )
    }?;
    let no_animation = BOOL::from(true);
    // SAFETY: our own window; the attribute is read during the call.
    unsafe {
        let _ = DwmSetWindowAttribute(
            window,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const no_animation).cast(),
            size_of::<BOOL>() as u32,
        );
    }
    Ok(window)
}

/// Session lock reports to one window, until dropped. Drop it before the window.
pub(crate) struct SessionWatch(HWND);

impl SessionWatch {
    pub(crate) fn new(window: HWND) -> Option<Self> {
        // SAFETY: a window of this thread; undone in `drop`.
        match unsafe { WTSRegisterSessionNotification(window, NOTIFY_FOR_THIS_SESSION) } {
            Ok(()) => Some(Self(window)),
            // The lock still takes the focus away, which closes the overlay too.
            Err(error) => {
                tracing::warn!(code = error.code().0, "no session notifications");
                None
            }
        }
    }
}

impl Drop for SessionWatch {
    fn drop(&mut self) {
        // SAFETY: registered by `new`.
        let _ = unsafe { WTSUnRegisterSessionNotification(self.0) };
    }
}

/// The window of one monitor together with its picture. Lives on one thread.
pub(super) struct Overlay {
    window: HWND,
    session: Option<SessionWatch>,
    /// Declared after `window`: the window is destroyed before its picture is freed.
    pub(super) shot: Shot,
}

impl Overlay {
    /// Creates and paints the window without activating it.
    pub(super) fn show(shot: Shot) -> windows::core::Result<Self> {
        let window = create_popup(CLASS_NAME, shot.bounds())?;
        // SAFETY: our own window. The DC in the user data stays valid as long as
        // the window, see `shot`.
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, shot.dc().0 as isize);
            let _ = ShowWindow(window, SW_SHOWNA);
            let _ = windows::Win32::Graphics::Gdi::UpdateWindow(window);
        }
        Ok(Self {
            window,
            session: None,
            shot,
        })
    }

    pub(super) fn id(&self) -> isize {
        self.window.0 as isize
    }

    /// Asks Windows to report a session lock to this window.
    pub(super) fn watch_session(&mut self) {
        self.session = SessionWatch::new(self.window);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        // SAFETY: created on this thread (the type is not Send).
        unsafe {
            // Unregistered while the window still exists.
            self.session = None;
            // Painting must not reach a picture that is about to be freed.
            SetWindowLongPtrW(self.window, GWLP_USERDATA, 0);
            if let Err(error) = DestroyWindow(self.window) {
                tracing::warn!(code = error.code().0, "could not destroy an overlay");
            }
        }
    }
}
