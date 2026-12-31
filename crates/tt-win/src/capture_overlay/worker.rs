//! The overlay thread: the windows, the message loop and the way out.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Instant;

use tt_core::capture::{Point, Rect};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId, INFINITE};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetCursorPos, GetForegroundWindow,
    GetWindowThreadProcessId, HWND_TOPMOST, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_NOREMOVE, PM_REMOVE, PeekMessageW, QS_ALLINPUT, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE,
    SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, WindowFromPoint,
};

use super::announce::{self, Announcer};
use super::input::{Front, Input, Step};
use super::scene::{self, Item, Monitor};
use super::stage::Stage;
use super::{
    Appearance, CloseReason, Command, Flags, Mode, OverlayEvent, ScreenImage, View, window,
};
use crate::focus::Target;
use crate::handle::hwnd;
use crate::screen_pick::worker::give_back;
use crate::win_event::Hook;

type Notify<'a> = &'a dyn Fn(OverlayEvent);

pub(super) struct Request {
    pub(super) screens: Vec<ScreenImage>,
    pub(super) appearance: Appearance,
    pub(super) mode: Mode,
}

/// Everything about one overlay. It lives outside the part that may panic, so that it is
/// always released.
struct Session {
    mode: Mode,
    previous: Option<Target>,
    hook: Option<Hook>,
    stage: Stage,
    view: View,
    items: Vec<Item>,
    input: Input,
    announcer: Announcer,
    announced: Option<Rect>,
}

pub(super) fn run(
    request: Request,
    commands: &Receiver<Command>,
    flags: &Flags,
    ready: &SyncSender<u32>,
    notify: Notify<'_>,
) {
    // SAFETY: affects this thread only, so that all coordinates are physical.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut message = MSG::default();
    // SAFETY: creates this thread's message queue before anyone posts to it.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: no preconditions.
    if ready.send(unsafe { GetCurrentThreadId() }).is_err() {
        return;
    }
    let mut session = Session {
        mode: request.mode,
        previous: None,
        hook: None,
        stage: Stage::new(request.appearance),
        view: View::default(),
        items: Vec::new(),
        input: Input::default(),
        announcer: Announcer::new(),
        announced: None,
    };
    let outcome = catch_unwind(AssertUnwindSafe(|| {
        session.open(request.screens)?;
        let window = session.stage.first_window(session.focused());
        notify(OverlayEvent::Ready { window });
        Ok(session.serve(commands, notify))
    }));
    let reason = match outcome {
        Ok(Ok(reason) | Err(reason)) => reason,
        Err(_) => {
            tracing::error!("the overlay thread panicked");
            CloseReason::Failed
        }
    };
    session.close(reason, flags);
    drop(session);
    flags.finished.store(true, SeqCst);
    if catch_unwind(AssertUnwindSafe(|| notify(OverlayEvent::Closed(reason)))).is_err() {
        tracing::error!("overlay event callback panicked");
    }
}

fn failed(error: windows::core::Error) -> CloseReason {
    tracing::warn!(code = error.code().0, "the overlay could not be shown");
    CloseReason::Failed
}

impl Session {
    /// Creates and paints the windows, then takes the keyboard.
    fn open(&mut self, screens: Vec<ScreenImage>) -> Result<(), CloseReason> {
        window::set_cursor(self.view.cursor, false);
        self.stage.build(screens).map_err(failed)?;
        for window in self.stage.windows() {
            self.announcer.mark_live(window);
        }
        if self.mode != Mode::Shown {
            self.stage.watch_session();
            return Ok(());
        }
        self.previous = Target::foreground();
        self.stage.show();
        let overlay = self.focused();
        if Target::from_window(overlay).is_none() {
            return Err(CloseReason::Failed);
        }
        if !crate::flyout::take(overlay, &mut self.previous) {
            tracing::warn!("the capture overlay did not get the keyboard");
            return Err(CloseReason::Blocked);
        }
        self.stage.watch_session();
        // Sees the keyboard leave a companion, which no overlay window is told about.
        let events = (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND);
        self.hook = Hook::new(events, (0, 0), 0, Some(window::foreground_changed));
        if self.hook.is_none() {
            tracing::warn!("the foreground window is not watched");
            return Err(CloseReason::Failed);
        }
        Ok(())
    }

    /// The overlay that has, or should get, the keyboard.
    fn focused(&self) -> isize {
        // SAFETY: no preconditions.
        let front = unsafe { GetForegroundWindow() }.0 as isize;
        if self.stage.owns(front) {
            return front;
        }
        let mut at = Default::default();
        // SAFETY: a valid out pointer; fails on a locked desktop, then the first one is used.
        let at = unsafe { GetCursorPos(&mut at) }
            .is_ok()
            .then_some(Point { x: at.x, y: at.y });
        self.stage.first_window_at(at)
    }

    /// Runs the message loop until something closes the overlay.
    fn serve(&mut self, commands: &Receiver<Command>, notify: Notify<'_>) -> CloseReason {
        let mut message = MSG::default();
        loop {
            while let Some((raw, modifiers)) = window::take() {
                let now = Instant::now();
                let step = self.input.on(raw, modifiers, self.view.escape, now);
                if let Some(reason) = self.act(step, notify) {
                    return reason;
                }
            }
            if let Some(reason) = self.obey(commands, notify) {
                return reason;
            }
            self.announce();
            let now = Instant::now();
            let timeout = self.input.deadline().map_or(INFINITE, |at| {
                let left = at.saturating_duration_since(now).as_millis();
                // Rounded up, so that the deadline has passed when the wait ends.
                u32::try_from(left)
                    .unwrap_or(u32::MAX - 1)
                    .saturating_add(1)
            });
            // SAFETY: waits for this thread's messages only, then a standard pump.
            unsafe {
                MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
            }
            let step = self.input.expired(Instant::now());
            if let Some(reason) = self.act(step, notify) {
                return reason;
            }
        }
    }

    fn act(&mut self, step: Option<Step>, notify: Notify<'_>) -> Option<CloseReason> {
        match step? {
            Step::Report(event) => notify(event),
            Step::Close(reason) => return Some(reason),
            Step::CheckFocus => {
                let front = self.front();
                let step = self.input.focus(front, Instant::now());
                return self.act(step, notify);
            }
        }
        None
    }

    fn front(&self) -> Front {
        // SAFETY: no preconditions.
        let front = unsafe { GetForegroundWindow() };
        let id = front.0 as isize;
        if id == 0 {
            return Front::Nobody;
        }
        if self.stage.owns(id) || window::is_companion(id) {
            return Front::Ours;
        }
        let mut pid = 0;
        // SAFETY: any handle value may be queried; `pid` is a valid out pointer.
        unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
        // SAFETY: no preconditions.
        if pid == unsafe { GetCurrentProcessId() } {
            Front::SameProcess
        } else {
            Front::OtherProcess
        }
    }

    /// Carries out what was sent, painting once however many views are waiting.
    fn obey(&mut self, commands: &Receiver<Command>, notify: Notify<'_>) -> Option<CloseReason> {
        let mut view = None;
        let mut dirty = Vec::new();
        let mut recheck = false;
        for command in commands.try_iter() {
            self.input.answered();
            match command {
                Command::View(next) => view = Some(*next),
                Command::Patch(at, picture) => dirty.extend(self.stage.patch(at, &picture)),
                Command::Companions(list) => {
                    raise(&list);
                    window::set_companions(list);
                    // Looked at again whatever was doubted: a window that lost its name here
                    // may have the keyboard already, its events judged by the old list.
                    recheck = self.mode == Mode::Shown;
                }
                Command::Close => return Some(CloseReason::Asked),
            }
        }
        if let Some(next) = view {
            let cursor_changed = next.cursor != self.view.cursor;
            self.view = next;
            if cursor_changed {
                window::set_cursor(self.view.cursor, self.pointer_is_over_us());
            }
            let items = self.stage.scene(&self.view);
            dirty.extend(scene::changed(&self.items, &items));
            self.items = items;
        }
        if !dirty.is_empty() {
            self.stage.repaint(&dirty, &self.items);
        }
        if recheck {
            return self.act(Some(Step::CheckFocus), notify);
        }
        None
    }

    fn pointer_is_over_us(&self) -> bool {
        let mut at = Default::default();
        // SAFETY: a valid out pointer; then a query without preconditions.
        unsafe { GetCursorPos(&mut at).is_ok() && self.stage.owns(WindowFromPoint(at).0 as isize) }
    }

    /// Says the selection once it rests: not on every step of a drag.
    fn announce(&mut self) {
        let selected = self.view.selection.map(|s| s.rect);
        if self.input.dragging() || selected == self.announced {
            return;
        }
        self.announced = selected;
        if let Some(rect) = selected {
            let window = hwnd(self.focused());
            self.announcer.say(window, &announce::text(rect));
        }
    }

    /// Hands the focus back, then destroys every window and picture.
    fn close(&mut self, reason: CloseReason, flags: &Flags) {
        self.hook = None;
        // After a focus loss the user chose another window.
        if self.mode == Mode::Shown
            && reason != CloseReason::FocusLost
            && self.front() == Front::Ours
        {
            give_back(self.previous, flags.dropped.load(SeqCst));
        }
        for window in self.stage.windows() {
            self.announcer.forget(window);
        }
        self.stage.clear();
        window::set_companions(Vec::new());
        // Messages recorded while closing belong to nobody.
        while window::take().is_some() {}
    }
}

/// Lifts the caller's windows above the overlay, without waiting for their thread.
fn raise(windows: &[isize]) {
    let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
    for &window in windows {
        // SAFETY: plain window call; a bad handle returns an error.
        let raised = unsafe { SetWindowPos(hwnd(window), Some(HWND_TOPMOST), 0, 0, 0, 0, flags) };
        if let Err(error) = raised {
            tracing::warn!(code = error.code().0, "could not raise a companion window");
        }
    }
}

/// The scale of a monitor, 100 for 96 DPI.
pub(super) fn percent(dpi: u32) -> u32 {
    (dpi.max(96) * 100 + 48) / 96
}

pub(super) fn monitor(screen: &ScreenImage) -> Monitor {
    Monitor {
        bounds: Rect {
            origin: screen.origin,
            width: screen.picture.width(),
            height: screen.picture.height(),
        },
        percent: percent(screen.dpi),
    }
}
