//! The window being captured: whether it is still there as it was, whether it may be sent
//! input right now, and the wheel input itself.

use tt_core::capture::scroll::{End, Gate, ScrollStop, Sent};
use tt_core::capture::{Point, Rect};
use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromPoint};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput,
    VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, SM_CMONITORS, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SPI_GETMOUSEWHEELROUTING,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetCursorPos, SystemParametersInfoW, WindowFromPoint,
};

use super::middle;
use crate::focus::Target;
use crate::handle::hwnd;
use crate::input::{self, OWN_INPUT};
use crate::window_at::{cursor_position, hosted_app};

/// Wheel routing "to the window under the pointer" (`MOUSEWHEEL_ROUTING_MOUSE_POS`): the
/// setting "Scroll inactive windows when I hover over them". 0 sends the wheel to the window
/// with the keyboard, 1 does so for desktop programs and not for packaged apps.
const ROUTING_POINTER: u32 = 2;
const ROUTING_HYBRID: u32 = 1;
/// How far the pointer may sit from where it was put.
const POINTER_SLACK: i32 = 3;

pub(super) struct Watched {
    target: Target,
    at: Point,
    bounds: Option<RECT>,
    screen: [i32; 5],
    elevated: bool,
    /// Where the pointer was put for the wheel.
    pointer: Option<(i32, i32)>,
}

impl Watched {
    pub(super) fn new(target: Target, region: Rect) -> Self {
        Self {
            target,
            at: middle(region),
            bounds: bounds(target.id()),
            screen: screen(),
            elevated: target.is_above_us(),
            pointer: None,
        }
    }

    pub(super) fn check(&self) -> Result<(), End> {
        if !self.target.is_valid() {
            return Err(End::TargetClosed);
        }
        if screen() != self.screen {
            return Err(End::DisplayChanged);
        }
        // SAFETY: any handle value may be queried.
        let minimized = unsafe { IsIconic(hwnd(self.target.id())) }.as_bool();
        if minimized || bounds(self.target.id()) != self.bounds {
            return Err(End::TargetChanged);
        }
        Ok(())
    }

    pub(super) fn forget_pointer(&mut self) {
        self.pointer = None;
    }

    pub(super) fn gate(&self) -> Gate {
        if self.elevated {
            return Gate::Stop(ScrollStop::Elevated);
        }
        let moved = self.pointer.is_some_and(|(x, y)| {
            cursor_position().is_none_or(|(nx, ny)| {
                (nx - x).abs() > POINTER_SLACK || (ny - y).abs() > POINTER_SLACK
            })
        });
        if moved || button_down() {
            return Gate::Stop(ScrollStop::PointerMoved);
        }
        if !self.in_front() {
            return Gate::Stop(ScrollStop::FocusLost);
        }
        if !self.under_pointer() {
            return Gate::Stop(ScrollStop::Covered);
        }
        // Our panel keeps the keyboard, so the focus is not moved to make the wheel arrive.
        let packaged = hosted_app(hwnd(self.target.id())).is_some();
        if !wheel_arrives(wheel_routing(), self.target.is_foreground(), packaged) {
            return Gate::Stop(ScrollStop::WheelElsewhere);
        }
        // Ctrl or Shift held would turn the wheel into zooming or sideways scrolling.
        if input::held_modifiers().any() {
            return Gate::Paused;
        }
        Gate::Clear
    }

    /// The target or one of our own windows has the keyboard.
    fn in_front(&self) -> bool {
        // SAFETY: no preconditions.
        let front = unsafe { GetForegroundWindow() };
        let mut pid = 0;
        // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        pid == self.target.pid() || pid == std::process::id()
    }

    /// The target is the window the wheel would reach.
    fn under_pointer(&self) -> bool {
        let at = POINT {
            x: self.at.x,
            y: self.at.y,
        };
        // SAFETY: a plain value, then whatever handle it gave.
        let root = unsafe { GetAncestor(WindowFromPoint(at), GA_ROOT) };
        root.0 as isize == self.target.id()
    }

    /// Checks everything again, puts the pointer on the region once, and turns the wheel.
    pub(super) fn wheel(&mut self, delta: i32) -> Result<Sent, ScrollStop> {
        if permit(self.gate())? == Sent::Paused {
            return Ok(Sent::Paused);
        }
        if self.pointer.is_none() {
            // SAFETY: plain values.
            unsafe { SetCursorPos(self.at.x, self.at.y) }.map_err(|_| ScrollStop::InputFailed)?;
            // Where Windows really put it.
            self.pointer = cursor_position();
        }
        let wheel = INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    // Windows counts away from the person as positive: up. Signed data goes
                    // through the unsigned field as its bits.
                    mouseData: delta.saturating_neg() as u32,
                    dwFlags: MOUSEEVENTF_WHEEL,
                    time: 0,
                    dwExtraInfo: OWN_INPUT,
                },
            },
        };
        // SAFETY: a valid slice with the matching element size.
        let sent = unsafe { SendInput(&[wheel], size_of::<INPUT>() as i32) };
        if sent == 1 {
            Ok(Sent::Yes)
        } else {
            Err(ScrollStop::InputFailed)
        }
    }
}

/// What the last look before sending allows.
pub(super) fn permit(gate: Gate) -> Result<Sent, ScrollStop> {
    match gate {
        Gate::Clear => Ok(Sent::Yes),
        Gate::Paused => Ok(Sent::Paused),
        Gate::Stop(reason) => Err(reason),
    }
}

/// Whether a wheel turn at the pointer reaches the target.
pub(super) fn wheel_arrives(routing: u32, target_focused: bool, packaged: bool) -> bool {
    target_focused || routing == ROUTING_POINTER || (routing == ROUTING_HYBRID && packaged)
}

fn wheel_routing() -> u32 {
    // Windows' own default, kept when the setting cannot be read.
    let mut routing = ROUTING_HYBRID;
    // SAFETY: the action writes one DWORD through the pointer.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETMOUSEWHEELROUTING,
            0,
            Some((&raw mut routing).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    routing
}

fn button_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .into_iter()
        // SAFETY: no preconditions.
        .any(|key| unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0)
}

fn bounds(window: isize) -> Option<RECT> {
    let mut rect = RECT::default();
    // SAFETY: any handle value may be queried; a valid out pointer. No message is sent.
    unsafe { GetWindowRect(hwnd(window), &mut rect) }.ok()?;
    Some(rect)
}

/// The virtual screen and the number of monitors.
fn screen() -> [i32; 5] {
    [
        SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
        SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN,
        SM_CMONITORS,
    ]
    // SAFETY: no preconditions.
    .map(|metric| unsafe { GetSystemMetrics(metric) })
}

pub(super) fn dpi_at(at: Point) -> u32 {
    // SAFETY: a plain value.
    let monitor = unsafe { MonitorFromPoint(POINT { x: at.x, y: at.y }, MONITOR_DEFAULTTONEAREST) };
    let (mut x, mut y) = (96, 96);
    // SAFETY: valid out pointers. On failure the values stay 96.
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
    x
}
