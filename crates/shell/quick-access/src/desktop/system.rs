//! The real desktop, over `tt_win`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
#[cfg(test)]
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::ui::{Pk, Qa, QuickWindow, Tokens};
use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::platform::windows::{CornerPreference, WindowExtWindows};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, PhysicalPosition, Timer};
use tt_core::quick_access::{Item, OpenWindow, Point, parse_pins};
use tt_core::switcher::WindowList;
use tt_win::focus::Target;
use tt_win::shell_items::{self, Icon, Presence, ShellTarget};
use tt_win::thumbnail;
use tt_win::window_style::{
    Rect, cursor_position, monitor_at, move_window, set_tool_window, window_rect,
};
use tt_win::windows_list::{self, WindowState};

use super::{
    Desktop, DialogDone, FocusTarget, Job, LaunchDone, Poster, RunningWindow, Screen, Shell, Signal,
};

/// Where an uncloaked cold/warm window sits until DWM cloaking is active.
const OFF_SCREEN: i32 = -20_000;
/// Safety bound in case winit coalesces the first redraw request.
const REVEAL_FALLBACK: Duration = Duration::from_millis(50);

#[cfg(test)]
static REUSED_NATIVE: AtomicUsize = AtomicUsize::new(0);
#[cfg(test)]
static FALLBACK_REVEALS: AtomicUsize = AtomicUsize::new(0);

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PresentStats {
    pub(crate) reused_native: usize,
    pub(crate) fallback_reveals: usize,
}

#[cfg(test)]
pub(crate) fn reset_present_stats() {
    REUSED_NATIVE.store(0, Ordering::Relaxed);
    FALLBACK_REVEALS.store(0, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn present_stats() -> PresentStats {
    PresentStats {
        reused_native: REUSED_NATIVE.load(Ordering::Relaxed),
        fallback_reveals: FALLBACK_REVEALS.load(Ordering::Relaxed),
    }
}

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

    fn monitor_scales(&self) -> Vec<f32> {
        let mut scales = Vec::new();
        let mut seen = Vec::new();
        if let Ok(displays) = tt_win::monitors::displays() {
            for display in displays {
                let scale = display.monitor.dpi as f32 / 96.0;
                let key = (scale * 100.0).round() as u32;
                if !seen.contains(&key) {
                    seen.push(key);
                    scales.push(scale);
                }
            }
        }
        if scales.is_empty()
            && let Some(screen) = self.screen()
        {
            scales.push(screen.scale);
        }
        scales
    }

    fn animations_enabled(&self) -> bool {
        shell_items::animations_enabled()
    }

    fn foreground(&self) -> Option<Rc<dyn FocusTarget>> {
        // closing must not bring the Start menu back
        let target = Target::foreground().filter(|front| !tt_win::flyout::is_shell(front))?;
        Some(Rc::new(Previous(target)))
    }

    fn warm_window(&self, ui: &QuickWindow, ready: Box<dyn FnOnce(Option<isize>)>) {
        ui.window()
            .set_position(PhysicalPosition::new(OFF_SCREEN, OFF_SCREEN));
        if ui.show().is_err() {
            return ready(None);
        }
        let ui_task = ui.clone_strong();
        let spawned = slint::spawn_local(async move {
            let made = ui_task.window().winit_window().await;
            let handle = made.ok().and_then(|_| native_handle(ui_task.window()));
            if let Some(handle) = handle {
                let _ = thumbnail::set_cloaked(handle, true);
                style_once(&ui_task, handle);
                frost(&ui_task, handle, tt_win::backdrop::apply);
                tt_win::backdrop::keep_material(handle);
            }
            let _ = ui_task.hide();
            ready(handle);
        });
        if spawned.is_err() {
            let _ = ui.hide();
        }
    }

    fn present(
        &self,
        ui: &QuickWindow,
        (x, y, width, height): (i32, i32, i32, i32),
        handle: isize,
        signal: Rc<dyn Fn(Signal)>,
    ) -> Result<(), slint::PlatformError> {
        let started = Instant::now();
        let at = Rect {
            x,
            y,
            width,
            height,
        };
        let previous = Target::foreground();
        let window = ui.window();
        let hooks = install_hooks(ui, signal.clone());
        let live_handle = (handle != 0)
            .then_some(handle)
            .filter(|&h| native_handle(window) == Some(h));
        if let Some(handle) = live_handle {
            #[cfg(test)]
            REUSED_NATIVE.fetch_add(1, Ordering::Relaxed);
            // Warm path: cloak, restore alpha, refresh material, place, show, paint, then uncloak.
            let _ = thumbnail::set_cloaked(handle, true);
            let _ = thumbnail::set_alpha(handle, 255);
            frost(ui, handle, tt_win::backdrop::apply);
            tt_win::backdrop::keep_material(handle);
            window.set_position(PhysicalPosition::new(x, y));
            place_twice(handle, at);
            arm_reveal(ui, handle, at, previous, signal, hooks, started);
            window.show()?;
            place_twice(handle, at);
            window.request_redraw();
            return Ok(());
        }
        // Cold path: show off-screen, await native handle via winit_window(), cloak, style, paint, reveal.
        window.set_position(PhysicalPosition::new(OFF_SCREEN, OFF_SCREEN));
        window.show()?;
        let ui = ui.clone_strong();
        slint::spawn_local(async move {
            let made = ui.window().winit_window().await;
            let Some(handle) = made.ok().and_then(|_| native_handle(ui.window())) else {
                signal(Signal::NoFocus);
                return;
            };
            if !ui.window().is_visible() {
                return;
            }
            let _ = thumbnail::set_cloaked(handle, true);
            let _ = thumbnail::set_alpha(handle, 255);
            style_once(&ui, handle);
            frost(&ui, handle, tt_win::backdrop::apply);
            tt_win::backdrop::keep_material(handle);
            place_twice(handle, at);
            arm_reveal(&ui, handle, at, previous, signal, hooks, started);
            ui.window().request_redraw();
        })
        .map(drop)
        .map_err(|error| slint::PlatformError::Other(error.to_string()))
    }

    fn hide_window(&self, ui: &QuickWindow, _handle: isize) {
        ui.window()
            .on_winit_window_event(|_, _| EventResult::Propagate);
        if let Err(error) = ui.hide() {
            tracing::warn!(%error, "popup not hidden");
        }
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

#[derive(Default)]
struct WindowHooks {
    had_focus: bool,
    revealed: bool,
    waiting_paint: bool,
    reveal: Option<Box<dyn FnOnce()>>,
}

fn install_hooks(ui: &QuickWindow, signal: Rc<dyn Fn(Signal)>) -> Rc<RefCell<WindowHooks>> {
    let hooks = Rc::new(RefCell::new(WindowHooks::default()));
    let state = hooks.clone();
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::RedrawRequested => {
                let pending = {
                    let mut h = state.borrow_mut();
                    if h.waiting_paint {
                        h.waiting_paint = false;
                        h.reveal.take()
                    } else {
                        None
                    }
                };
                if let Some(reveal) = pending {
                    // Run on the next event-loop turn right after Slint finishes presenting this frame.
                    Timer::single_shot(Duration::ZERO, reveal);
                }
            }
            WindowEvent::Focused(true) => {
                state.borrow_mut().had_focus = true;
                if let Some(ui) = weak.upgrade()
                    && !ui.global::<Qa>().get_card().shown
                    && !ui.global::<Pk>().get_shown()
                {
                    ui.invoke_focus_filter();
                }
            }
            WindowEvent::Focused(false) => {
                let should_close = {
                    let h = state.borrow();
                    h.had_focus && h.revealed
                };
                if should_close {
                    let signal = signal.clone();
                    // the window must not be hidden from inside its own event
                    Timer::single_shot(Duration::ZERO, move || signal(Signal::FocusLost));
                }
            }
            _ => {}
        }
        EventResult::Propagate
    });
    hooks
}

fn style_once(ui: &QuickWindow, handle: isize) {
    ui.window().with_winit_window(|native| {
        native.set_skip_taskbar(true);
        native.set_corner_preference(CornerPreference::Round);
        native.set_undecorated_shadow(true);
    });
    if let Err(error) = set_tool_window(handle) {
        tracing::warn!(%error, "popup not styled");
    }
    // emoji for the filter arrive as two halves
    if let Err(error) = tt_win::text_input::join_surrogates(handle, tt_ui::char_typer(ui)) {
        tracing::warn!(%error, "emoji may not be typed into the popup");
    }
}

fn place_twice(handle: isize, at: Rect) {
    // twice: moving onto a monitor with another DPI changes the window size on the first call
    for _ in 0..2 {
        if window_rect(handle).is_ok_and(|now| now != at)
            && let Err(error) = move_window(handle, at)
        {
            tracing::warn!(%error, "popup not placed");
        }
    }
}

fn arm_reveal(
    ui: &QuickWindow,
    handle: isize,
    at: Rect,
    previous: Option<Target>,
    signal: Rc<dyn Fn(Signal)>,
    hooks: Rc<RefCell<WindowHooks>>,
    started: Instant,
) {
    let weak = ui.as_weak();
    let hooks_for_reveal = hooks.clone();
    let do_reveal = Rc::new(RefCell::new(Some(Box::new(move |from_fallback: bool| {
        let Some(strong) = weak.upgrade() else {
            return;
        };
        if !strong.window().is_visible() {
            return;
        }
        {
            let mut h = hooks_for_reveal.borrow_mut();
            if h.revealed {
                return;
            }
            h.revealed = true;
            h.waiting_paint = false;
            h.reveal = None;
        }
        #[cfg(test)]
        if from_fallback {
            FALLBACK_REVEALS.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(test))]
        let _ = from_fallback;
        place_twice(handle, at);
        if let Err(error) = thumbnail::set_cloaked(handle, false) {
            tracing::debug!(%error, "popup not uncloaked");
        }
        if let Err(error) = thumbnail::announce_pointer(handle) {
            tracing::debug!(%error, "pointer not announced to the popup");
        }
        tt_win::backdrop::keep_material(handle);
        let paint_ms = started.elapsed().as_millis() as u64;
        // not winit's `focus_window`: it injects an Alt press that can stay down
        // the Start menu and other flyouts are dismissed first
        let mut prev = previous;
        let focused = tt_win::flyout::take(handle, &mut prev);
        tracing::debug!(
            paint_ms,
            present_ms = started.elapsed().as_millis() as u64,
            focused,
            "Quick Access presented"
        );
        if focused {
            signal(Signal::Focused(handle));
        } else {
            signal(Signal::NoFocus);
        }
    }) as Box<dyn FnOnce(bool)>)));

    let first = do_reveal.clone();
    {
        let mut h = hooks.borrow_mut();
        h.waiting_paint = true;
        h.reveal = Some(Box::new(move || {
            if let Some(run) = first.borrow_mut().take() {
                run(false);
            }
        }));
    }
    // Safety fallback in case winit coalesced the redraw request.
    Timer::single_shot(REVEAL_FALLBACK, move || {
        if let Some(run) = do_reveal.borrow_mut().take() {
            run(true);
        }
    });
}

#[cfg(test)]
mod tests;
