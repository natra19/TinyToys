//! The real desktop: a worker thread, a clipboard thread, the Windows file dialogs, the native
//! window and two Slint timers.

use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::Duration;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Theme;
use slint::{ComponentHandle, LogicalSize, PhysicalPosition, Timer, TimerMode};
use tt_win::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};
use tt_win::file_dialog::{self, Dialog, Request};
use tt_win::focus::Target;
use tt_win::window_style::{cursor_position, monitor_at};

use crate::ui::CompareWindow;
use crate::window::{Clip, Desktop, Job, Reply, Reporter, SaveTo, TimerKind};

/// Longest a stop waits for one thread: the UI thread must not stand still. The work was told
/// to cancel; what cannot stop ends by itself.
const STOP_WAIT: Duration = Duration::from_millis(100);

/// The saves asked for and not written yet, of every run.
#[derive(Clone, Default)]
pub(super) struct Saves(Arc<(Mutex<usize>, Condvar)>);

/// One of them; done when dropped.
struct Saving(Saves);

impl Saves {
    fn begin(&self) -> Saving {
        *self.0.0.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Saving(self.clone())
    }

    /// Blocks until all are written: for the end of the process only.
    pub(super) fn wait(&self) {
        let (count, done) = &*self.0;
        let count = count.lock().unwrap_or_else(PoisonError::into_inner);
        drop(done.wait_while(count, |count| *count > 0));
    }
}

impl Drop for Saving {
    fn drop(&mut self) {
        let (count, done) = &*self.0.0;
        *count.lock().unwrap_or_else(PoisonError::into_inner) -= 1;
        done.notify_all();
    }
}

/// A thread that runs what it is sent, in order. Dropping it waits a short while for it.
struct Lane {
    jobs: Option<mpsc::Sender<Job>>,
    finished: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Lane {
    fn start(name: &str) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (done, finished) = mpsc::channel();
        let thread = thread::Builder::new().name(name.into()).spawn(move || {
            for job in queue {
                // one job's panic does not end the thread
                if catch_unwind(AssertUnwindSafe(job)).is_err() {
                    tracing::error!("a Compare & Format job crashed");
                }
            }
            // nobody waits when the stop gave up
            let _ = done.send(());
        })?;
        Ok(Self {
            jobs: Some(jobs),
            finished,
            thread: Some(thread),
        })
    }

    fn run(&self, job: Job) {
        if !self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(job).is_ok())
        {
            tracing::error!("a Compare & Format thread is gone");
        }
    }
}

impl Drop for Lane {
    fn drop(&mut self) {
        self.jobs = None;
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            // a crate call cannot be stopped; its result has nowhere to go
            tracing::info!("a Compare & Format thread is left to finish");
        } else if let Some(thread) = self.thread.take() {
            // it has sent its last message
            let _ = thread.join();
        }
    }
}

pub(super) struct Live {
    worker: Lane,
    clipboard: Lane,
    report: Reporter,
    dialogs: RefCell<Vec<Dialog>>,
    previous: RefCell<Option<Target>>,
    validate: Timer,
    working: Timer,
    placed: Rc<Cell<Option<(u16, u16)>>>,
    saves: Saves,
}

impl Live {
    pub(super) fn start(report: Reporter, saves: Saves) -> std::io::Result<Self> {
        Ok(Self {
            worker: Lane::start("tt-compare-worker")?,
            clipboard: Lane::start("tt-compare-clipboard")?,
            report,
            dialogs: RefCell::default(),
            previous: RefCell::new(None),
            validate: Timer::default(),
            working: Timer::default(),
            placed: Rc::default(),
            saves,
        })
    }

    fn timer(&self, kind: TimerKind) -> &Timer {
        match kind {
            TimerKind::Validate => &self.validate,
            TimerKind::Working => &self.working,
        }
    }

    fn keep(&self, dialog: Result<Dialog, file_dialog::DialogError>, token: u64, saving: bool) {
        match dialog {
            Ok(dialog) => self.dialogs.borrow_mut().push(dialog),
            Err(error) => {
                tracing::warn!(%error, "no file dialog");
                (self.report)(Reply::DialogFailed { token, saving });
            }
        }
    }
}

/// A normal entry, as if the user had copied it: history allowed, no private markers.
fn write(text: String) -> bool {
    let items = vec![Item::Text(text)];
    let privacy = Privacy::default();
    clipboard::write(items, Retention::Normal, &privacy, None, READ_TIMEOUT)
        .inspect_err(|error| tracing::warn!(%error, "not copied"))
        .is_ok()
}

impl Desktop for Live {
    fn run(&self, job: Job) {
        self.worker.run(job);
    }

    fn reporter(&self) -> Reporter {
        self.report.clone()
    }

    fn read_clipboard(&self, token: u64) {
        let report = self.report.clone();
        self.clipboard.run(Box::new(move || {
            let clip = Clip::of(clipboard::read(READ_TIMEOUT));
            report(Reply::Clipboard { token, clip });
        }));
    }

    fn copy(&self, text: String) {
        let report = self.report.clone();
        self.clipboard
            .run(Box::new(move || report(Reply::Copied(write(text)))));
    }

    fn open_file(&self, token: u64, request: Request, owner: &slint::Window) {
        let report = self.report.clone();
        let owner = handle(owner).unwrap_or(0);
        let dialog = file_dialog::open(owner, request, move |chosen| {
            report(match chosen {
                Ok(path) => Reply::Chosen { token, path },
                Err(error) => {
                    tracing::warn!(%error, "the open dialog failed");
                    Reply::DialogFailed {
                        token,
                        saving: false,
                    }
                }
            });
        });
        self.keep(dialog, token, false);
    }

    fn save_file(&self, token: u64, request: Request, owner: &slint::Window) {
        let report = self.report.clone();
        let owner = handle(owner).unwrap_or(0);
        let dialog = file_dialog::save(owner, request, move |chosen| {
            report(match chosen {
                Ok(target) => Reply::Target {
                    token,
                    target: target.map(|t| Box::new(t) as Box<dyn SaveTo>),
                },
                Err(error) => {
                    tracing::warn!(%error, "the save dialog failed");
                    Reply::DialogFailed {
                        token,
                        saving: true,
                    }
                }
            });
        });
        self.keep(dialog, token, true);
    }

    fn close_dialogs(&self) {
        for dialog in self.dialogs.borrow_mut().drain(..) {
            dialog.close();
        }
    }

    fn remember_focus(&self) {
        // the hidden window behind the tray menu is not somewhere to go back to
        *self.previous.borrow_mut() = Target::foreground().filter(Target::is_visible);
    }

    fn return_focus(&self) {
        if let Some(previous) = self.previous.borrow_mut().take() {
            previous.activate();
        }
    }

    fn has_keyboard(&self, window: &slint::Window) -> bool {
        handle(window)
            .and_then(Target::from_window)
            .is_some_and(|target| target.is_foreground())
    }

    fn activate(&self, window: &slint::Window) {
        activate(window);
    }

    fn save(&self, job: Job) {
        let saving = self.saves.begin();
        self.worker.run(Box::new(move || {
            let _saving = saving;
            job();
        }));
    }

    fn placed(&self) -> Option<(u16, u16)> {
        self.placed.get()
    }

    fn present(&self, ui: &CompareWindow, size: (u16, u16), dark: bool) {
        self.placed.set(place(ui.window(), size));
        let placed = self.placed.clone();
        let weak = ui.as_weak();
        let spawned = slint::spawn_local(async move {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.window().winit_window().await.is_ok() {
                // the frame is known only now
                placed.set(place(ui.window(), size));
                title_theme(ui.window(), dark);
                activate(ui.window());
                if let Some(handle) = handle(ui.window()) {
                    tt_win::dpi_drag::keep_steady_when_dragged(handle);
                }
                // emoji for the text fields arrive as two halves
                if let Some(handle) = handle(ui.window())
                    && let Err(error) =
                        tt_win::text_input::join_surrogates(handle, tt_ui::char_typer(&ui))
                {
                    tracing::warn!(%error, "emoji may not be typed into this window");
                }
            }
        });
        if let Err(error) = spawned {
            tracing::warn!(%error, "Compare & Format window not set up");
        }
    }

    fn retheme(&self, ui: &CompareWindow, dark: bool) {
        title_theme(ui.window(), dark);
    }

    fn arm(&self, timer: TimerKind, after: Duration, fire: Box<dyn FnOnce()>) {
        let mut fire = Some(fire);
        self.timer(timer)
            .start(TimerMode::SingleShot, after, move || {
                if let Some(fire) = fire.take() {
                    fire();
                }
            });
    }

    fn disarm(&self, timer: TimerKind) {
        self.timer(timer).stop();
    }
}

fn handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

/// Not winit's `focus_window`: it injects an Alt press that can stay down.
fn activate(window: &slint::Window) {
    if let Some(handle) = handle(window)
        && !Target::from_window(handle).is_some_and(|target| target.activate())
    {
        tracing::warn!("Compare & Format did not get the keyboard");
    }
}

fn title_theme(window: &slint::Window, dark: bool) {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    window.with_winit_window(|native| native.set_theme(Some(theme)));
}

/// Sizes the window to `size`, but no larger than the work area of the monitor under the
/// cursor, and centres it there.
fn place(window: &slint::Window, size: (u16, u16)) -> Option<(u16, u16)> {
    let monitor = cursor_position().and_then(monitor_at).ok()?;
    let scale = monitor.dpi as f32 / 96.0;
    // the title bar and borders, once the native window exists
    let frame = window.with_winit_window(|native| {
        let (outer, inner) = (native.outer_size(), native.inner_size());
        (
            outer.width.saturating_sub(inner.width) as i32,
            outer.height.saturating_sub(inner.height) as i32,
        )
    });
    let (extra_x, extra_y) = frame.unwrap_or((0, 0));
    let fit =
        |wanted: u16, area: i32, extra: i32| f32::from(wanted).min((area - extra) as f32 / scale);
    let width = fit(size.0, monitor.work.width, extra_x);
    let height = fit(size.1, monitor.work.height, extra_y);
    window.set_size(LogicalSize::new(width, height));
    let outer = (
        (width * scale).round() as i32 + extra_x,
        (height * scale).round() as i32 + extra_y,
    );
    window.set_position(PhysicalPosition::new(
        monitor.work.x + (monitor.work.width - outer.0).max(0) / 2,
        monitor.work.y + (monitor.work.height - outer.1).max(0) / 2,
    ));
    Some((width.round() as u16, height.round() as u16))
}

#[cfg(test)]
mod tests;
