//! The real desktop: a thread for views, one for export previews, one for local data, one for the clipboard, one per
//! running request, the Windows save dialog, the native window and two Slint timers.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Theme;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalSize, PhysicalPosition, Timer, TimerMode};
use tt_http::store::RecycleBin;
use tt_win::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};
use tt_win::file_dialog::{self, Dialog, Request};
use tt_win::focus::Target;
use tt_win::known_folders::UserFolder;
use tt_win::window_style::{cursor_position, monitor_at};

use crate::adapters::Bin;
use crate::jobs::lane::{Job, Lane, STOP_WAIT};
use crate::jobs::transport::{Transport, Windows};
use crate::ui::{HttpData, HttpWindow};
use crate::window::desktop::{Certificates, Clip, Desktop, Reply, Reporter, SaveTo, TimerKind};

/// Writes of local data not finished yet, of every run.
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

pub(super) struct Live {
    views: Lane,
    exports: Lane,
    disk: Lane,
    clipboard: Lane,
    requests: RefCell<Vec<thread::JoinHandle<()>>>,
    transport: Arc<Windows>,
    report: Reporter,
    dialogs: RefCell<Vec<Dialog>>,
    previous: RefCell<Option<Target>>,
    validate: Timer,
    elapsed: Timer,
    card: Timer,
    environment: Timer,
    placed: Rc<Cell<Option<(u16, u16)>>>,
    saves: Saves,
}

impl Live {
    pub(super) fn start(report: Reporter, saves: Saves) -> std::io::Result<Self> {
        Ok(Self {
            views: Lane::start("tt-http-views")?,
            exports: Lane::start("tt-http-export")?,
            disk: Lane::start("tt-http-disk")?,
            clipboard: Lane::start("tt-http-clipboard")?,
            requests: RefCell::default(),
            transport: Arc::default(),
            report,
            dialogs: RefCell::default(),
            previous: RefCell::new(None),
            validate: Timer::default(),
            elapsed: Timer::default(),
            card: Timer::default(),
            environment: Timer::default(),
            placed: Rc::default(),
            saves,
        })
    }

    fn timer(&self, kind: TimerKind) -> &Timer {
        match kind {
            TimerKind::Validate => &self.validate,
            TimerKind::Elapsed => &self.elapsed,
            TimerKind::Card => &self.card,
            TimerKind::Environment => &self.environment,
        }
    }
}

/// An entry like one the user copied; a private one stays out of history and cloud sync.
fn write(text: String, private: bool) -> bool {
    let items = vec![Item::Text(text)];
    let privacy = if private {
        Privacy::excluded()
    } else {
        Privacy::default()
    };
    clipboard::write(items, Retention::Normal, &privacy, None, READ_TIMEOUT)
        .inspect_err(|error| tracing::warn!(%error, "not copied"))
        .is_ok()
}

impl Live {
    fn keep_dialog(&self, dialog: Result<Dialog, file_dialog::DialogError>) {
        match dialog {
            Ok(dialog) => self.dialogs.borrow_mut().push(dialog),
            Err(error) => {
                tracing::warn!(%error, "no dialog");
                (self.report)(Reply::DialogFailed);
            }
        }
    }
}

impl Desktop for Live {
    fn run(&self, job: Job) {
        self.views.run(job);
    }

    fn aside(&self, job: Job) {
        self.exports.run(job);
    }

    fn disk(&self, job: Job) {
        let saving = self.saves.begin();
        self.disk.run(Box::new(move || {
            let _saving = saving;
            job();
        }));
    }

    fn request(&self, job: Job) {
        let spawned = thread::Builder::new()
            .name("tt-http-request".into())
            .spawn(job);
        match spawned {
            Ok(handle) => {
                let mut requests = self.requests.borrow_mut();
                requests.retain(|request| !request.is_finished());
                requests.push(handle);
            }
            Err(error) => tracing::error!(%error, "no thread for a request"),
        }
    }

    fn join_requests(&self) {
        let until = Instant::now() + STOP_WAIT;
        for request in self.requests.borrow_mut().drain(..) {
            while !request.is_finished() && Instant::now() < until {
                thread::sleep(Duration::from_millis(5));
            }
            // one still inside a system call ends by itself; its answer has nowhere to go
            if request.is_finished() {
                let _ = request.join();
            }
        }
    }

    fn transport(&self) -> Arc<dyn Transport> {
        self.transport.clone()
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

    fn copy(&self, text: String, private: bool) {
        let report = self.report.clone();
        self.clipboard.run(Box::new(move || {
            report(Reply::Copied(write(text, private)));
        }));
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
                    Reply::DialogFailed
                }
            });
        });
        match dialog {
            Ok(dialog) => self.dialogs.borrow_mut().push(dialog),
            Err(error) => {
                tracing::warn!(%error, "no save dialog");
                (self.report)(Reply::DialogFailed);
            }
        }
    }

    fn choose_file(&self, token: u64, request: Request, owner: &slint::Window) {
        let report = self.report.clone();
        let owner = handle(owner).unwrap_or(0);
        let dialog = file_dialog::open(owner, request, move |chosen| {
            let path = chosen.unwrap_or_else(|error| {
                tracing::warn!(%error, "the open dialog failed");
                None
            });
            report(Reply::Picked { token, path });
        });
        self.keep_dialog(dialog);
    }

    fn choose_folder(&self, token: u64, owner: &slint::Window) {
        let report = self.report.clone();
        let owner = handle(owner).unwrap_or(0);
        let dialog = file_dialog::open_folder(owner, move |chosen| {
            let path = chosen.unwrap_or_else(|error| {
                tracing::warn!(%error, "the folder dialog failed");
                None
            });
            report(Reply::Picked { token, path });
        });
        self.keep_dialog(dialog);
    }

    fn documents(&self) -> Option<PathBuf> {
        tt_win::known_folders::user_folder(UserFolder::Documents)
            .inspect_err(|error| tracing::warn!(%error, "no Documents folder"))
            .ok()
    }

    fn bin(&self) -> Arc<dyn RecycleBin + Send + Sync> {
        Arc::new(Bin)
    }

    fn open_url(&self, url: String) {
        let report = self.report.clone();
        self.views.run(Box::new(move || {
            // only ever an authorization page of the web
            let web = url.starts_with("https://") || url.starts_with("http://");
            if !web || tt_win::shell::open_url(&url).is_err() {
                tracing::warn!("the sign-in page was not opened");
                report(Reply::Window(Box::new(|window| {
                    window.toast("Couldn't open the browser.");
                })));
            }
        }));
    }

    fn certificates(&self) -> Certificates {
        Box::new(tt_win::cert_store::list)
    }

    fn reveal(&self, path: PathBuf) {
        self.views.run(Box::new(move || {
            if let Err(error) = tt_win::shell::reveal_in_explorer(&path) {
                tracing::warn!(%error, "not shown in Explorer");
            }
        }));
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

    fn placed(&self) -> Option<(u16, u16)> {
        self.placed.get()
    }

    fn present(&self, ui: &HttpWindow, size: (u16, u16), dark: bool) {
        self.placed.set(place(ui.window(), size));
        let weak_focus = ui.as_weak();
        ui.window().on_winit_window_event(move |_, event| {
            if matches!(event, WindowEvent::Focused(true)) {
                let weak = weak_focus.clone();
                // not from inside the event: the answer changes the window
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(ui) = weak.upgrade() {
                        ui.global::<HttpData<'_>>().invoke_act("focused".into(), 0);
                    }
                });
            }
            EventResult::Propagate
        });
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
            tracing::warn!(%error, "HTTP Client window not set up");
        }
    }

    fn retheme(&self, ui: &HttpWindow, dark: bool) {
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
        tracing::warn!("HTTP Client did not get the keyboard");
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
