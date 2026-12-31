//! Mouse button presses from raw input, to draw the click rings. Only the mouse is registered:
//! no key is ever delivered here. No hook, and nothing is kept.

use std::io;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use tt_core::capture::Point;
use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIDEV_REMOVE, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, HWND_MESSAGE, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, RI_MOUSE_LEFT_BUTTON_DOWN,
    RI_MOUSE_MIDDLE_BUTTON_DOWN, RI_MOUSE_RIGHT_BUTTON_DOWN, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_INPUT, WM_QUIT,
};
use windows::core::w;

use crate::grab::DpiAware;

/// Generic desktop page, mouse.
const USAGE_PAGE: u16 = 0x01;
const MOUSE: u16 = 0x02;

/// Whether this input is a press of the left, right or middle button.
pub(crate) fn is_press(input: &RAWINPUT) -> bool {
    if input.header.dwType != RIM_TYPEMOUSE.0 {
        return false;
    }
    // SAFETY: the header says that the union holds mouse data, and every bit pattern of the
    // button word is a number.
    let flags = u32::from(unsafe { input.data.mouse.Anonymous.Anonymous.usButtonFlags });
    let downs =
        RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN | RI_MOUSE_MIDDLE_BUTTON_DOWN;
    flags & downs != 0
}

/// Listening on a thread of its own until dropped.
pub(crate) struct ClickListener {
    thread: u32,
    join: Option<JoinHandle<()>>,
}

impl ClickListener {
    /// `pressed` is called with the pointer's place in physical pixels, on that thread.
    pub(crate) fn start(pressed: impl Fn(Point) + Send + 'static) -> io::Result<Self> {
        let (report, ready) = mpsc::sync_channel(1);
        let join = thread::Builder::new()
            .name("tt-record-mouse".into())
            .spawn(move || listen(&report, &pressed))?;
        let thread = ready
            .recv()
            .map_err(|_| io::Error::other("the listener ended"))??;
        Ok(Self {
            thread,
            join: Some(join),
        })
    }
}

impl Drop for ClickListener {
    fn drop(&mut self) {
        // SAFETY: the thread made its message queue before it reported its id.
        let posted = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(join)) = (posted, self.join.take()) {
            // A panic there ends the listening as well.
            let _ = join.join();
        }
    }
}

fn register(device: RAWINPUTDEVICE) -> windows::core::Result<()> {
    // SAFETY: one complete entry and the size of its type.
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}

fn listen(report: &mpsc::SyncSender<io::Result<u32>>, pressed: &dyn Fn(Point)) {
    let _dpi = DpiAware::enter();
    let mut message = MSG::default();
    // SAFETY: a valid out pointer; creates the queue that `WM_QUIT` is posted to.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: a system class and a message-only window: nothing is shown.
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
    };
    let window = match window {
        Ok(window) => window,
        Err(error) => {
            let _ = report.send(Err(io::Error::other(error)));
            return;
        }
    };
    let registered = register(RAWINPUTDEVICE {
        usUsagePage: USAGE_PAGE,
        usUsage: MOUSE,
        // Also while other programs have the focus.
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window,
    });
    match registered {
        Ok(()) => {
            // SAFETY: no preconditions.
            let _ = report.send(Ok(unsafe { GetCurrentThreadId() }));
            // SAFETY: a valid out pointer. Zero is `WM_QUIT`, -1 an error.
            while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
                if message.message == WM_INPUT
                    && let Some(at) = pressed_at(message.lParam)
                {
                    pressed(at);
                }
                // SAFETY: a message just received; the default procedure frees raw input.
                unsafe { DispatchMessageW(&message) };
            }
            let removed = register(RAWINPUTDEVICE {
                usUsagePage: USAGE_PAGE,
                usUsage: MOUSE,
                dwFlags: RIDEV_REMOVE,
                ..Default::default()
            });
            if let Err(error) = removed {
                tracing::warn!(code = error.code().0, "raw input stays registered");
            }
        }
        Err(error) => {
            let _ = report.send(Err(io::Error::other(error)));
        }
    }
    // SAFETY: the window this thread made.
    let _ = unsafe { DestroyWindow(window) };
}

/// Where the pointer is, if this `WM_INPUT` is a button press.
fn pressed_at(handle: LPARAM) -> Option<Point> {
    let mut input = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the handle of the message being handled; the buffer is `size` bytes.
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(handle.0 as *mut _),
            RID_INPUT,
            Some((&raw mut input).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read == u32::MAX || !is_press(&input) {
        return None;
    }
    let mut at = POINT::default();
    // SAFETY: a valid out pointer.
    unsafe { GetCursorPos(&mut at) }.ok()?;
    Some(Point { x: at.x, y: at.y })
}

/// Whether this process has the mouse registered.
#[cfg(test)]
pub(crate) fn registered() -> bool {
    use windows::Win32::UI::Input::GetRegisteredRawInputDevices;

    let mut devices = [RAWINPUTDEVICE::default(); 8];
    let mut count = devices.len() as u32;
    let size = size_of::<RAWINPUTDEVICE>() as u32;
    // SAFETY: room for `count` entries of `size` bytes.
    let found =
        unsafe { GetRegisteredRawInputDevices(Some(devices.as_mut_ptr()), &mut count, size) };
    found != u32::MAX
        && devices[..found as usize]
            .iter()
            .any(|d| d.usUsagePage == USAGE_PAGE && d.usUsage == MOUSE)
}
