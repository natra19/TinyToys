//! The pins thread: the pinned list, and what each command and event does to it.

use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError};
use std::time::Duration;

use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, EVENT_OBJECT_DESTROY, EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_REORDER,
    EVENT_SYSTEM_FOREGROUND, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, TranslateMessage,
};

use super::border::{self, Border};
use super::geometry::{border_rect, thickness_px};
use super::hooks::{Hooks, WindowEvent, take_events};
use super::{BorderStyle, Command, PinEvent, UnpinReason, target};

/// How long a z-order change may take before it counts as failed.
const PIN_CONFIRM: Duration = Duration::from_millis(500);
const UNPIN_CONFIRM: Duration = Duration::from_millis(300);

type Notify = Box<dyn Fn(PinEvent) + Send>;

struct Pin {
    window: isize,
    /// A reused handle belongs to another process.
    pid: u32,
    border: Option<Border>,
    title: String,
    /// Owned windows that were topmost before the pin.
    keep: Vec<isize>,
}

struct Worker {
    style: BorderStyle,
    notify: Notify,
    pins: Vec<Pin>,
    hooks: Hooks,
    /// Commands taken from the channel and not yet run.
    backlog: VecDeque<Command>,
}

/// Runs until `Stop` or until every sender is gone.
pub(super) fn run(
    style: BorderStyle,
    notify: Notify,
    inbox: &Receiver<Command>,
    ready: &SyncSender<windows::core::Result<u32>>,
) {
    // SAFETY: affects this thread only, so that all coordinates are physical.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut message = MSG::default();
    // SAFETY: creates this thread's message queue before anyone posts to it.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    let started = border::register_class()
        // SAFETY: no preconditions.
        .map(|()| unsafe { GetCurrentThreadId() });
    let failed = started.is_err();
    if ready.send(started).is_err() || failed {
        return;
    }
    let mut worker = Worker {
        style,
        notify,
        pins: Vec::new(),
        hooks: Hooks::default(),
        backlog: VecDeque::new(),
    };
    // SAFETY: a standard message loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message was just filled by GetMessageW.
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| worker.turn(inbox)));
        match outcome {
            Ok(true) => {}
            Ok(false) => break,
            Err(_) => tracing::error!("the pins thread recovered from a panic"),
        }
    }
    worker.release_all();
}

impl Worker {
    /// Handles everything queued; false once told to stop.
    fn turn(&mut self, inbox: &Receiver<Command>) -> bool {
        loop {
            if !self.receive(inbox) {
                return false;
            }
            match self.backlog.pop_front() {
                Some(Command::Pin(window)) => self.pin(window),
                Some(Command::Unpin(window)) => {
                    // Unpins that arrived together share one wait.
                    let mut windows = vec![window];
                    while let Some(&Command::Unpin(next)) = self.backlog.front() {
                        windows.push(next);
                        self.backlog.pop_front();
                    }
                    self.unpin(&windows, UnpinReason::Asked);
                }
                Some(Command::SetStyle(style)) => {
                    self.style = style;
                    self.pins.iter_mut().for_each(|p| place(p, style));
                }
                Some(Command::UnpinLeftovers) => self.unpin_leftovers(),
                Some(Command::Stop) | None => break,
            }
        }
        for event in take_events() {
            self.on_event(event);
        }
        true
    }

    /// Fills the backlog; false on a stop request, which overtakes whatever waits.
    fn receive(&mut self, inbox: &Receiver<Command>) -> bool {
        loop {
            match inbox.try_recv() {
                Ok(Command::Stop) | Err(TryRecvError::Disconnected) => return false,
                Ok(command) => self.backlog.push_back(command),
                Err(TryRecvError::Empty) => return true,
            }
        }
    }

    fn emit(&self, event: PinEvent) {
        if catch_unwind(AssertUnwindSafe(|| (self.notify)(event))).is_err() {
            tracing::error!("pin event callback panicked");
        }
    }

    fn position(&self, window: isize) -> Option<usize> {
        self.pins.iter().position(|p| p.window == window)
    }

    fn pin(&mut self, window: isize) {
        if self.position(window).is_some() {
            return;
        }
        let pid = target::pid(window);
        let keep = target::topmost_owned(window);
        if pid == 0 || !make_topmost(window, &keep) {
            self.emit(PinEvent::PinFailed { window });
            return;
        }
        let border = Border::new()
            .inspect_err(|e| tracing::warn!(code = e.code().0, "no border window"))
            .ok();
        self.pins.push(Pin {
            window,
            pid,
            border,
            title: String::new(),
            keep,
        });
        let hooked = self.watch();
        // A close or hide before the hooks were in place raised no event for us.
        let stayed =
            target::pid(window) == pid && target::is_visible(window) && target::is_topmost(window);
        let Some(mut pin) = self.pins.pop() else {
            return;
        };
        if !stayed {
            if target::pid(window) == pid {
                release(&[window], &pin.keep);
            }
            self.watch();
            self.emit(PinEvent::PinFailed { window });
            return;
        }
        if !hooked {
            // Without events the border could not follow.
            pin.border = None;
        }
        // Read after the hooks, so that no change falls between the two.
        pin.title = target::title(window);
        place(&mut pin, self.style);
        let event = PinEvent::Pinned {
            window,
            border: pin.border.is_some(),
            title: pin.title.clone(),
        };
        self.pins.push(pin);
        self.emit(event);
    }

    fn watch(&mut self) -> bool {
        let mut pids: Vec<u32> = self.pins.iter().map(|p| p.pid).collect();
        pids.sort_unstable();
        pids.dedup();
        let complete = self.hooks.watch(&pids);
        #[cfg(feature = "test-support")]
        super::probe::record_hooks(self.hooks.count());
        complete
    }

    fn unpin(&mut self, windows: &[isize], reason: UnpinReason) {
        let mut ended = Vec::new();
        for &window in windows {
            if let Some(index) = self.position(window) {
                ended.push(self.pins.remove(index));
            }
        }
        if ended.is_empty() {
            return;
        }
        // Vanished windows take no request.
        ended.iter_mut().for_each(|p| p.border = None);
        let alive = |p: &&Pin| target::pid(p.window) == p.pid;
        if reason == UnpinReason::LostTopmost {
            // It needs no request either.
            ended
                .iter()
                .filter(alive)
                .for_each(|p| target::remove_mark(p.window));
        } else {
            release_pins(ended.iter().filter(alive));
        }
        self.watch();
        for pin in ended {
            let window = pin.window;
            self.emit(PinEvent::Unpinned { window, reason });
        }
    }

    fn release_all(&mut self) {
        release_pins(self.pins.iter().filter(|p| target::pid(p.window) == p.pid));
        self.pins.clear();
        self.watch();
    }

    fn unpin_leftovers(&mut self) {
        let leftovers: Vec<isize> = target::marked_windows()
            .into_iter()
            .filter(|&w| self.position(w).is_none())
            .collect();
        release(&leftovers, &[]);
        if !leftovers.is_empty() {
            self.emit(PinEvent::LeftoversUnpinned {
                count: leftovers.len(),
            });
        }
    }

    fn on_event(&mut self, event: WindowEvent) {
        let WindowEvent { event, window } = event;
        if event == EVENT_SYSTEM_FOREGROUND || event == EVENT_OBJECT_REORDER {
            // Also catches a missed destroy or hide event.
            let windows: Vec<isize> = self.pins.iter().map(|p| p.window).collect();
            windows.into_iter().for_each(|w| self.refresh(w));
        } else if event == EVENT_OBJECT_DESTROY {
            self.unpin(&[window], UnpinReason::Gone);
        } else if event == EVENT_OBJECT_NAMECHANGE {
            self.retitle(window);
        } else {
            self.refresh(window);
        }
    }

    /// Brings one pin in line with what its window looks like now.
    fn refresh(&mut self, window: isize) {
        let Some(index) = self.position(window) else {
            return;
        };
        let pid = self.pins[index].pid;
        if target::pid(window) != pid || !target::is_visible(window) {
            self.unpin(&[window], UnpinReason::Gone);
        } else if !target::is_topmost(window) {
            self.unpin(&[window], UnpinReason::LostTopmost);
        } else {
            place(&mut self.pins[index], self.style);
        }
    }

    fn retitle(&mut self, window: isize) {
        let Some(index) = self.position(window) else {
            return;
        };
        let title = target::title(window);
        if self.pins[index].title != title {
            self.pins[index].title.clone_from(&title);
            self.emit(PinEvent::TitleChanged { window, title });
        }
    }
}

/// Marks the window and makes it topmost, or leaves it as it was.
fn make_topmost(window: isize, keep: &[isize]) -> bool {
    // Topmost without our mark is the program's own doing and not ours to undo.
    if !target::exists(window) || (target::is_topmost(window) && !target::has_mark(window)) {
        return false;
    }
    if !target::set_mark(window) {
        return false;
    }
    // The wait passes over a vanished window, so look again.
    let stuck = target::request_topmost(window, true)
        && target::await_topmost(&[window], true, PIN_CONFIRM)
        && target::is_topmost(window);
    if !stuck {
        // Queued after the first request, so a window that wakes up ends not topmost.
        release(&[window], keep);
    }
    stuck
}

fn release_pins<'a>(pins: impl Iterator<Item = &'a Pin>) {
    let (mut windows, mut keep) = (Vec::new(), Vec::new());
    for pin in pins {
        windows.push(pin.window);
        keep.extend_from_slice(&pin.keep);
    }
    release(&windows, &keep);
}

/// Takes the windows out of the topmost band in one batch, then puts `keep` back.
fn release(windows: &[isize], keep: &[isize]) {
    for &window in windows {
        if !target::request_topmost(window, false) {
            tracing::warn!("could not ask a window to leave the topmost band");
        }
    }
    target::await_topmost(windows, false, UNPIN_CONFIRM);
    windows.iter().for_each(|&w| target::remove_mark(w));
    for &owned in keep {
        // Fails only for a window that is gone.
        target::request_topmost(owned, true);
    }
}

/// Moves, shows or hides the border of one pin.
fn place(pin: &mut Pin, style: BorderStyle) {
    let window = pin.window;
    let Some(border) = pin.border.as_mut() else {
        return;
    };
    let hidden = !style.show || target::is_minimised(window) || target::is_cloaked(window);
    let spot = (!hidden)
        .then(|| target::shape(window))
        .flatten()
        .and_then(|(shape, dpi)| {
            let thickness = thickness_px(style.thickness, dpi);
            border_rect(shape, thickness).map(|area| (area, thickness))
        });
    match spot {
        Some((area, thickness)) => border.show(area, thickness, style.color, window),
        None => border.hide(),
    }
}
