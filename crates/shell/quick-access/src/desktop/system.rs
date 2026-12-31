//! The real desktop, over `tt_win`.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use crate::ui::{QuickWindow, Tokens};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, PhysicalPosition, Timer, Weak};
use tt_core::quick_access::{Item, OpenWindow, Point, parse_pins};
use tt_core::switcher::WindowList;
use tt_win::focus::Target;
use tt_win::shell_items::{self, Icon, Presence, ShellTarget};
use tt_win::window_style::{
    Rect, cursor_position, monitor_at, move_window, set_tool_window, window_rect,
};
use tt_win::windows_list::{self, WindowState};

use super::{
    Desktop, DialogDone, FocusTarget, Job, LaunchDone, Poster, RunningWindow, Screen, Shell, Signal,
};

/// The native window is made by the event loop shortly after `show`.
const HANDLE_TRIES: u32 = 100;
const HANDLE_WAIT: Duration = Duration::from_millis(5);

struct Previous(Target);

impl FocusTarget for Previous {
    fn activate(&self) {
        // a window that is gone leaves the choice to Windows
        if !self.0.activate() {
            tracing::debug!("the window in front could not be restored");
        }
    }
}

pub(crate) struct System;

impl Desktop for System {
    fn screen(&self) -> Option<Screen> {
        let cursor = cursor_position().ok()?;
        let monitor = monitor_at(cursor).ok()?;
        let edges = |r: Rect| (r.x, r.y, r.x + r.width, r.y + r.height);
        Some(Screen {
            cursor: Point {
                x: cursor.x,
                y: cursor.y,
            },
            work: edges(monitor.work),
            bounds: edges(monitor.bounds),
            scale: monitor.dpi as f32 / 96.0,
        })
    }

    fn animations_enabled(&self) -> bool {
        shell_items::animations_enabled()
    }

    fn foreground(&self) -> Option<Rc<dyn FocusTarget>> {
        // closing must not bring the Start menu back
        let target = Target::foreground().filter(|front| !tt_win::flyout::is_shell(front))?;
        Some(Rc::new(Previous(target)))
    }

    fn present(
        &self,
        ui: &QuickWindow,
        (x, y, width, height): (i32, i32, i32, i32),
        signal: Rc<dyn Fn(Signal)>,
    ) -> Result<(), slint::PlatformError> {
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        let window = ui.window();
        watch_focus(window, signal.clone());
        window.set_position(PhysicalPosition::new(x, y));
        // the event loop made the window, hidden, while the layout was being read
        if let Some(handle) = native_handle(window) {
            frost(ui, handle, tt_win::backdrop::apply);
        }
        window.show()?;
        take_focus_later(ui.as_weak(), at, signal, HANDLE_TRIES);
        Ok(())
    }

    fn resize(&self, window: isize, (x, y, width, height): (i32, i32, i32, i32)) {
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        if let Err(error) = move_window(window, at) {
            tracing::warn!(%error, "popup not resized");
        }
    }

    fn set_alpha(&self, window: isize, alpha: u8) {
        if let Err(error) = tt_win::thumbnail::set_alpha(window, alpha) {
            tracing::debug!(%error, "popup not faded");
        }
    }

    fn switch_to(&self, window: isize, pid: u32) -> bool {
        windows_list::state(window, pid) == WindowState::Ready
            && Target::from_window(window).is_some_and(|target| target.activate())
    }

    fn pick_path(&self, owner: isize, folder: bool, done: DialogDone) -> Option<Box<dyn Fn()>> {
        let finish = |chosen: Result<Option<PathBuf>, tt_win::file_dialog::DialogError>| {
            done(chosen.unwrap_or_else(|error| {
                tracing::warn!(%error, "the file dialog failed");
                None
            }));
        };
        let opened = if folder {
            tt_win::file_dialog::open_folder(owner, finish)
        } else {
            tt_win::file_dialog::open(owner, Default::default(), finish)
        };
        let dialog = opened
            .inspect_err(|error| tracing::warn!(%error, "the file dialog did not open"))
            .ok()?;
        Some(Box::new(move || dialog.close()))
    }

    fn launch(&self, target: ShellTarget, done: LaunchDone) {
        shell_items::launch(target, done);
    }

    fn spawn(&self, job: Job) {
        let started = std::thread::Builder::new()
            .name("qa-worker".to_owned())
            .spawn(job);
        if let Err(error) = started {
            tracing::warn!(%error, "no worker thread");
        }
    }

    fn poster(&self) -> Poster {
        Arc::new(|job: Job| {
            if slint::invoke_from_event_loop(job).is_err() {
                tracing::debug!("the event loop is gone");
            }
        })
    }

    fn shell(&self) -> Arc<dyn Shell> {
        Arc::new(System)
    }
}

impl Shell for System {
    fn icon(&self, target: &ShellTarget, size: u32) -> Icon {
        shell_items::load_icon(target, size)
    }

    fn exists(&self, target: &ShellTarget) -> Presence {
        shell_items::check_exists(target)
    }

    fn pinned_exe(&self, target: &ShellTarget) -> Option<PathBuf> {
        shell_items::pinned_exe(target)
    }

    fn apps(&self) -> Option<Vec<shell_items::App>> {
        shell_items::installed_apps()
            .inspect_err(|error| tracing::warn!(%error, "no app list"))
            .ok()
    }

    fn start_pins(&self) -> Option<Vec<Item>> {
        let bytes = match fake_start() {
            Some(bytes) => bytes,
            None => shell_items::export_start_layout()
                .inspect_err(|error| tracing::warn!(%error, "Start was not read"))
                .ok()?,
        };
        let pins = parse_pins(&bytes);
        tracing::info!(count = pins.len(), "read the pins of Start");
        Some(crate::import::items(
            pins,
            shell_items::display_name,
            |name| std::env::var(name).ok(),
            shell_items::known_folder,
        ))
    }

    fn windows(&self, own: isize) -> Vec<RunningWindow> {
        let snapshot = match windows_list::read_fast() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                tracing::warn!(%error, "no window list");
                return Vec::new();
            }
        };
        let list = WindowList::build(&snapshot, &[own]);
        let text = |path: &PathBuf| path.to_string_lossy().into_owned();
        list.apps
            .iter()
            .flat_map(|app| &app.windows)
            .map(|window| {
                let raw = snapshot.windows.iter().find(|raw| raw.window == window.id);
                RunningWindow {
                    id: window.id,
                    pid: window.pid,
                    title: window.title.clone(),
                    minimized: window.minimized,
                    facts: raw.map_or_else(OpenWindow::default, |raw| OpenWindow {
                        app_user_model_id: raw.window_app_id.clone(),
                        process_app_user_model_id: raw.process_app_id.clone(),
                        exe_path: raw.exe.as_ref().map(text),
                    }),
                }
            })
            .collect()
    }

    fn known_folder(&self, name: &str) -> Option<String> {
        shell_items::known_folder(name)
    }
}

/// The export a test gives in place of this PC's: only with a test data folder.
fn fake_start() -> Option<Vec<u8>> {
    std::env::var_os("TINYTOYS_DATA_DIR")?;
    let file = std::env::var_os("TINYTOYS_FAKE_START")?;
    // an unreadable file stands for an export that found nothing
    Some(std::fs::read(file).unwrap_or_default())
}

fn native_handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

/// The backdrop behind the popup where it can have one; otherwise the popup stays opaque.
fn frost(ui: &QuickWindow, window: isize, apply: impl FnOnce(isize, bool) -> bool) {
    let tokens = ui.global::<Tokens<'_>>();
    tokens.set_glass(apply(window, tokens.get_dark()));
}

fn watch_focus(window: &slint::Window, signal: Rc<dyn Fn(Signal)>) {
    let mut had_focus = false;
    window.on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::Focused(true) => had_focus = true,
            WindowEvent::Focused(false) if had_focus => {
                let signal = signal.clone();
                // the window must not be hidden from inside its own event
                Timer::single_shot(Duration::ZERO, move || signal(Signal::FocusLost));
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn take_focus_later(ui: Weak<QuickWindow>, at: Rect, signal: Rc<dyn Fn(Signal)>, tries: u32) {
    Timer::single_shot(HANDLE_WAIT, move || {
        // the popup may be gone by now
        let Some(strong) = ui.upgrade() else {
            return;
        };
        if !strong.window().is_visible() {
            return;
        }
        match native_handle(strong.window()) {
            Some(handle) => take_focus(&strong, handle, at, &signal),
            None if tries > 0 => take_focus_later(ui, at, signal, tries - 1),
            None => signal(Signal::NoFocus),
        }
    });
}

fn take_focus(ui: &QuickWindow, handle: isize, at: Rect, signal: &Rc<dyn Fn(Signal)>) {
    ui.window().with_winit_window(|native| {
        native.set_skip_taskbar(true);
        native.set_corner_preference(CornerPreference::Round);
        native.set_undecorated_shadow(true);
    });
    if let Err(error) = set_tool_window(handle) {
        tracing::warn!(%error, "popup not styled");
    }
    // the size is wrong when the window was first made for another monitor's scale
    if window_rect(handle).is_ok_and(|now| now != at)
        && let Err(error) = move_window(handle, at)
    {
        tracing::warn!(%error, "popup not placed");
    }
    // emoji for the filter arrive as two halves
    if let Err(error) = tt_win::text_input::join_surrogates(handle, tt_ui::char_typer(ui)) {
        tracing::warn!(%error, "emoji may not be typed into the popup");
    }
    // in case the window did not exist yet when the popup was shown
    if !ui.global::<Tokens<'_>>().get_glass() {
        frost(ui, handle, tt_win::backdrop::apply);
    }
    tt_win::backdrop::keep_material(handle);
    // not winit's `focus_window`: it injects an Alt press that can stay down
    // the Start menu and other flyouts are dismissed first
    if tt_win::flyout::take(handle, &mut Target::foreground()) {
        signal(Signal::Focused(handle));
    } else {
        signal(Signal::NoFocus);
    }
}

#[cfg(test)]
mod tests;
