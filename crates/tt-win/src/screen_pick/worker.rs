//! The picking thread: capture, overlays, the message loop and the way out.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::SyncSender;

use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetForegroundWindow, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW,
    SetCursorPos, SetForegroundWindow,
};

use super::input::{Action, Keys, Wheel};
use super::overlay::{self, Button, Overlay, Raw};
use super::sample::{self, Picture};
use super::{Cancel, Fail, PickEvent, Requests};
use crate::focus::Target;
use crate::frozen;
use crate::handle::hwnd;
use crate::monitors;
use crate::window_style::{Monitor, Point, cursor_position};

const VK_SHIFT: i32 = 0x10;

type Notify<'a> = &'a dyn Fn(PickEvent);

/// How the picking ends; turned into the final event after the release.
#[derive(Debug, Clone, Copy)]
enum End {
    Picked(Point, tt_core::Rgb),
    Cancelled(Cancel),
    Failed(Fail),
}

impl End {
    fn event(self) -> PickEvent {
        match self {
            End::Picked(at, color) => PickEvent::Picked { at, color },
            End::Cancelled(why) => PickEvent::Cancelled(why),
            End::Failed(why) => PickEvent::Failed(why),
        }
    }
}

/// Everything that has to be released. It lives outside the part that may panic.
#[derive(Default)]
struct Screen {
    previous: Option<Target>,
    overlays: Vec<Overlay>,
    monitors: Vec<Monitor>,
}

/// Hands the focus to the window that had it before the overlay. With `dropped` the
/// thread that owns the handle is blocked in `drop`: nothing here may wait for it, so
/// there is no attaching to another thread's input.
pub(crate) fn give_back(previous: Option<Target>, dropped: bool) {
    let Some(previous) = previous.filter(|p| p.is_valid() && p.is_visible()) else {
        return;
    };
    if dropped {
        // SAFETY: any handle value may be passed.
        let _ = unsafe { SetForegroundWindow(hwnd(previous.id())) };
    } else {
        previous.activate();
    }
}

#[derive(Default)]
struct Input {
    keys: Keys,
    wheel: Wheel,
    /// The button that went down on an overlay.
    pressed: Option<Button>,
    last: Option<Point>,
}

pub(super) fn run(notify: Notify<'_>, requests: &Requests, ready: &SyncSender<u32>) {
    // SAFETY: affects this thread only, so that all coordinates are physical.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut message = MSG::default();
    // SAFETY: creates this thread's message queue before anyone posts to it.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: no preconditions.
    if ready.send(unsafe { GetCurrentThreadId() }).is_err() {
        return;
    }
    let mut screen = Screen::default();
    let outcome = catch_unwind(AssertUnwindSafe(|| match screen.open(requests) {
        Ok(()) => screen.pick(notify, requests),
        Err(end) => end,
    }));
    let end = outcome.unwrap_or_else(|_| {
        tracing::error!("the picking thread panicked");
        End::Failed(Fail::Overlay)
    });
    screen.close(end, requests);
    requests.finished.store(true, SeqCst);
    if catch_unwind(AssertUnwindSafe(|| notify(end.event()))).is_err() {
        tracing::error!("pick event callback panicked");
    }
}

/// A release counts only if its press was seen on an overlay.
fn released(input: &mut Input, button: Button) -> Option<Action> {
    if input.pressed != Some(button) {
        return None;
    }
    input.pressed = None;
    // SAFETY: releases what `capture_mouse` took.
    let _ = unsafe { ReleaseCapture() };
    Some(match button {
        Button::Left => Action::Pick,
        Button::Right => Action::Cancel,
    })
}

fn cancelled(requests: &Requests) -> Result<(), End> {
    if requests.cancel.load(SeqCst) {
        return Err(End::Cancelled(Cancel::Asked));
    }
    Ok(())
}

fn failed(fail: Fail) -> impl Fn(windows::core::Error) -> End {
    move |error| {
        tracing::warn!(code = error.code().0, ?fail, "picking failed");
        End::Failed(fail)
    }
}

#[cfg(feature = "test-support")]
fn injected(fault: super::probe::Fault, fail: Fail) -> Result<(), End> {
    if super::probe::hit(fault) {
        return Err(End::Failed(fail));
    }
    Ok(())
}

impl Screen {
    /// Captures, shows the overlays and takes the keyboard.
    fn open(&mut self, requests: &Requests) -> Result<(), End> {
        cancelled(requests)?;
        self.previous = Target::foreground();
        let displays = monitors::displays().map_err(|_| End::Failed(Fail::Capture))?;
        self.monitors = displays.iter().map(|d| d.monitor).collect();
        #[cfg(feature = "test-support")]
        injected(super::probe::Fault::Capture, Fail::Capture)?;
        let areas: Vec<_> = self.monitors.iter().map(|m| m.bounds).collect();
        let shots = frozen::capture(&areas).map_err(failed(Fail::Capture))?;
        cancelled(requests)?;
        overlay::register_class().map_err(failed(Fail::Overlay))?;
        for shot in shots {
            self.overlays
                .push(Overlay::show(shot).map_err(failed(Fail::Overlay))?);
        }
        // As if the last window had failed, with the others already up.
        #[cfg(feature = "test-support")]
        injected(super::probe::Fault::Window, Fail::Overlay)?;
        self.focus()
    }

    fn focus(&mut self) -> Result<(), End> {
        #[cfg(feature = "test-support")]
        injected(super::probe::Fault::Focus, Fail::Overlay)?;
        let id = self.under_cursor().ok_or(End::Failed(Fail::Overlay))?;
        // Only now, with the screen already frozen, is an open Start menu or other shell
        // flyout dismissed.
        if !crate::flyout::take(id, &mut self.previous) {
            tracing::warn!("the overlay did not get the keyboard");
            return Err(End::Failed(Fail::Overlay));
        }
        if let Some(first) = self.overlays.first_mut() {
            first.watch_session();
        }
        Ok(())
    }

    /// The overlay of the monitor the cursor is on, or the first one.
    fn under_cursor(&self) -> Option<isize> {
        let at = cursor_position().ok();
        let here = self
            .overlays
            .iter()
            .find(|o| at.is_some_and(|p| sample::contains(o.shot.bounds(), p)));
        here.or(self.overlays.first()).map(Overlay::id)
    }

    fn owns(&self, window: isize) -> bool {
        self.overlays.iter().any(|o| o.id() == window)
    }

    fn pictures(&self) -> Vec<Picture<'_>> {
        self.overlays
            .iter()
            .map(|o| Picture {
                bounds: o.shot.bounds(),
                bgra: o.shot.bgra(),
            })
            .collect()
    }

    /// Reports the cursor if it is on another pixel than last time.
    fn moved(&self, input: &mut Input, notify: Notify<'_>) {
        let Ok(at) = cursor_position() else {
            return;
        };
        let monitor = self
            .monitors
            .iter()
            .find(|m| sample::contains(m.bounds, at));
        if let Some(&monitor) = monitor
            && input.last != Some(at)
        {
            input.last = Some(at);
            let pixels = sample::around(&self.pictures(), at);
            notify(PickEvent::Moved {
                at,
                monitor,
                pixels,
            });
        }
    }

    /// Runs the message loop until something ends the picking.
    fn pick(&mut self, notify: Notify<'_>, requests: &Requests) -> End {
        let mut input = Input::default();
        let overlay = self.under_cursor().unwrap_or_default();
        notify(PickEvent::Ready { overlay });
        #[cfg(feature = "test-support")]
        assert!(
            !super::probe::hit(super::probe::Fault::Panic),
            "injected panic"
        );
        self.moved(&mut input, notify);
        let mut message = MSG::default();
        loop {
            while let Some(raw) = overlay::take() {
                if let Some(end) = self.handle(raw, &mut input, notify) {
                    return end;
                }
            }
            if let Err(end) = cancelled(requests) {
                return end;
            }
            // SAFETY: a standard message loop.
            unsafe {
                if GetMessageW(&mut message, None, 0, 0).0 <= 0 {
                    return End::Cancelled(Cancel::Asked);
                }
                DispatchMessageW(&message);
            }
        }
    }

    fn handle(&self, raw: Raw, input: &mut Input, notify: Notify<'_>) -> Option<End> {
        let action = match raw {
            Raw::MouseMoved => {
                self.moved(input, notify);
                None
            }
            Raw::ButtonDown(button) => {
                input.pressed = Some(button);
                self.capture_mouse();
                None
            }
            Raw::ButtonUp(button, at) => match released(input, button) {
                // Where the button went up: the cursor may have moved on since.
                Some(Action::Pick) => return self.pick_at(at),
                other => other,
            },
            Raw::CaptureLost => {
                input.pressed = None;
                None
            }
            Raw::Wheel(delta) => {
                let steps = input.wheel.turn(delta);
                (steps != 0).then_some(Action::Zoom(steps))
            }
            Raw::KeyDown { vk, repeat, alt } => {
                // SAFETY: no preconditions; the state as of the current message.
                let shift = unsafe { GetKeyState(VK_SHIFT) } < 0;
                input.keys.press(vk, repeat, shift, alt)
            }
            Raw::KeyUp(vk) => input.keys.release(vk),
            Raw::Deactivated(other) => {
                // SAFETY: no preconditions.
                let front = unsafe { GetForegroundWindow() }.0 as isize;
                let lost = !self.owns(other) && !self.owns(front);
                return lost.then_some(End::Cancelled(Cancel::FocusLost));
            }
            Raw::Close => Some(Action::Cancel),
            Raw::DisplayChanged => return Some(End::Cancelled(Cancel::DisplayChanged)),
            Raw::Locked => return Some(End::Cancelled(Cancel::Locked)),
        };
        self.act(action?, input, notify)
    }

    fn act(&self, action: Action, input: &mut Input, notify: Notify<'_>) -> Option<End> {
        match action {
            Action::Cancel => Some(End::Cancelled(Cancel::Asked)),
            Action::Pick => self.pick_at(cursor_position().ok()?),
            Action::Step(dx, dy) => {
                self.step(dx, dy);
                self.moved(input, notify);
                None
            }
            Action::Zoom(steps) => {
                notify(PickEvent::Zoom(steps));
                None
            }
        }
    }

    /// Nothing is picked outside every monitor.
    fn pick_at(&self, at: Point) -> Option<End> {
        let color = sample::color_at(&self.pictures(), at)?;
        Some(End::Picked(at, color))
    }

    /// Keeps the release coming to us wherever the button goes up.
    fn capture_mouse(&self) {
        if let Some(id) = self.under_cursor() {
            // SAFETY: our own window on this thread.
            unsafe { SetCapture(hwnd(id)) };
        }
    }

    fn step(&self, dx: i32, dy: i32) {
        let Ok(from) = cursor_position() else {
            return;
        };
        let areas: Vec<_> = self.monitors.iter().map(|m| m.bounds).collect();
        let to = sample::step(&areas, from, dx, dy);
        // SAFETY: no preconditions.
        if let Err(error) = unsafe { SetCursorPos(to.x, to.y) } {
            tracing::warn!(code = error.code().0, "could not move the cursor");
        }
    }

    /// Hands the focus back, then destroys every window and picture.
    fn close(&mut self, end: End, requests: &Requests) {
        // After a focus loss the user chose another window.
        if !matches!(end, End::Cancelled(Cancel::FocusLost))
            // SAFETY: no preconditions.
            && self.owns(unsafe { GetForegroundWindow() }.0 as isize)
        {
            give_back(self.previous, requests.dropped.load(SeqCst));
        }
        self.overlays.clear();
        // Messages recorded while closing belong to nobody.
        while overlay::take().is_some() {}
    }
}
