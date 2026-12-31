//! The real desktop: the system clock and locale, a thread that writes the clipboard, the
//! native window and one Slint timer.

use std::cell::RefCell;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Theme;
use slint::{ComponentHandle, PhysicalPosition, Timer, TimerMode};
use tt_core::units::Separators;
use tt_win::clipboard::{self, Item, Privacy, READ_TIMEOUT, Retention};
use tt_win::focus::Target;
use tt_win::window_style::{Rect, cursor_position, monitor_at};

use super::Report;
use crate::ui::{ConverterWindow, Dim};
use crate::window::Desktop;

/// Longest a stop waits for a write under way: one timeout of the clipboard and a little.
const STOP_WAIT: Duration = Duration::from_millis(2500);

pub(super) struct Live {
    /// Writes in the order asked, so that the last one wins.
    jobs: Option<mpsc::Sender<String>>,
    finished: mpsc::Receiver<()>,
    thread: Option<thread::JoinHandle<()>>,
    previous: RefCell<Option<Target>>,
    timer: Timer,
}

impl Live {
    pub(super) fn start(report: Report) -> std::io::Result<Self> {
        let (jobs, queue) = mpsc::channel::<String>();
        let (done, finished) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("tt-converter".into())
            .spawn(move || {
                for text in queue {
                    let written = write(&text);
                    report(text, written);
                }
                // nobody waits when the stop gave up
                let _ = done.send(());
            })?;
        Ok(Self {
            jobs: Some(jobs),
            finished,
            thread: Some(thread),
            previous: RefCell::new(None),
            timer: Timer::default(),
        })
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.jobs = None;
        if self.finished.recv_timeout(STOP_WAIT).is_err() {
            tracing::warn!("the Converter clipboard thread did not finish in time");
        } else if let Some(thread) = self.thread.take() {
            // it has sent its last message
            let _ = thread.join();
        }
    }
}

/// A normal entry, as if the user had copied it: history allowed, no private markers.
fn write(text: &str) -> bool {
    let items = vec![Item::Text(text.to_owned())];
    let privacy = Privacy::default();
    clipboard::write(items, Retention::Normal, &privacy, None, READ_TIMEOUT)
        .inspect_err(|error| tracing::warn!(%error, "the value was not copied"))
        .is_ok()
}

impl Desktop for Live {
    fn now(&self) -> Timestamp {
        Timestamp::now()
    }

    fn local_zone(&self) -> TimeZone {
        crate::system_zone()
    }

    fn separators(&self) -> Separators {
        tt_win::locale::separators()
    }

    fn copy(&self, text: String) {
        if !self
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(text).is_ok())
        {
            tracing::error!("the Converter clipboard thread is gone");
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

    fn present(&self, ui: &ConverterWindow, dark: bool) {
        place(ui);
        let weak = ui.as_weak();
        let spawned = slint::spawn_local(async move {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            if ui.window().winit_window().await.is_ok() {
                // the frame is known only now
                place(&ui);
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
            tracing::warn!(%error, "Converter window not set up");
        }
    }

    fn retheme(&self, ui: &ConverterWindow, dark: bool) {
        title_theme(ui.window(), dark);
    }

    fn arm(&self, after: Duration, fire: Box<dyn FnOnce()>) {
        let mut fire = Some(fire);
        self.timer.start(TimerMode::SingleShot, after, move || {
            if let Some(fire) = fire.take() {
                fire();
            }
        });
    }

    fn disarm(&self) {
        self.timer.stop();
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
        tracing::warn!("Converter did not get the keyboard");
    }
}

fn title_theme(window: &slint::Window, dark: bool) {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    window.with_winit_window(|native| native.set_theme(Some(theme)));
}

/// Centres the window in the work area of the monitor under the cursor.
fn place(ui: &ConverterWindow) {
    let Ok(monitor) = cursor_position().and_then(monitor_at) else {
        return;
    };
    let window = ui.window();
    let outer = window.with_winit_window(|native| native.outer_size());
    let size = outer.map_or_else(
        || {
            let dim = ui.global::<Dim<'_>>();
            let scale = monitor.dpi as f32 / 96.0;
            let px = |logical: f32| (logical * scale).round() as i32;
            (px(dim.get_window_width()), px(dim.get_window_height()))
        },
        |outer| (outer.width as i32, outer.height as i32),
    );
    let (x, y) = centred(monitor.work, size);
    window.set_position(PhysicalPosition::new(x, y));
}

/// The top left corner; a window larger than the area starts at its edge.
pub(super) fn centred(work: Rect, (width, height): (i32, i32)) -> (i32, i32) {
    (
        work.x + (work.width - width).max(0) / 2,
        work.y + (work.height - height).max(0) / 2,
    )
}
