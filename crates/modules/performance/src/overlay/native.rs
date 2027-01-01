//! The real overlay window: a Slint window made into an overlay by `tt-win`, and the watcher
//! of the foreground window. Everything here runs on the UI thread.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, LogicalSize, Model, ModelRc, PhysicalPosition, VecModel};
use tt_core::settings::OverlayBackground;
use tt_ui::{ToolWindow, create_tool_window};
use tt_win::overlay_window::{
    ForegroundFacts, OverlayStyle, WatchEvent, Watcher, foreground_facts,
};
use tt_win::window_style::{Point, window_rect};

use super::content::Content;
use super::place::Screen;
use super::scene::{Surroundings, compose_scene, measure_text};
use super::visibility::Foreground;
use super::window::{OverlayError, OverlayEvent, OverlayReport, OverlayWindow};
use crate::module::MakeOverlay;
use crate::ui::{OverlayItem, OverlayPanel, OverlaySurfaceData};

thread_local! {
    /// The overlays of this thread, for what the watcher's thread sends over.
    static OVERLAYS: RefCell<HashMap<u64, Rc<State>>> = RefCell::default();
    static NEXT: Cell<u64> = const { Cell::new(0) };
}

/// Makes the real overlay window. The app selects the winit backend and its window
/// attributes hook honours [`ToolWindow::Inactive`].
pub fn native_overlay() -> MakeOverlay {
    Box::new(|report| Ok(Box::new(NativeOverlay::new(report)?)))
}

/// The panel and, once its native window exists, the styles on it.
struct Shown {
    /// Declared first: the styles go before the window.
    style: Option<(OverlayStyle, isize)>,
    ui: OverlayPanel,
    /// Read when the window is made and when the background choice changes.
    surroundings: Surroundings,
    content: Content,
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.style = None;
        if let Err(error) = self.ui.hide() {
            tracing::warn!(%error, "overlay not hidden");
        }
    }
}

struct State {
    report: OverlayReport,
    shown: RefCell<Option<Shown>>,
    /// Asked for before the native window exists.
    at: Cell<Option<Point>>,
    opacity: Cell<u8>,
}

struct NativeOverlay {
    id: u64,
    state: Rc<State>,
    _watcher: Watcher,
}

fn front(facts: ForegroundFacts) -> Foreground {
    Foreground {
        covers_monitor: facts.covers_monitor,
        // TinyToys' own full screen windows, such as the colour picker, are no game
        shell: facts.shell || facts.own,
        exclusive: facts.exclusive,
        monitor: facts.monitor.map(|monitor| monitor.path),
        pid: facts.pid,
    }
}

/// Runs `work` with the overlay `id`, unless it was dropped.
fn with(id: u64, work: impl FnOnce(&Rc<State>)) {
    let state = OVERLAYS.with_borrow(|overlays| overlays.get(&id).cloned());
    if let Some(state) = state {
        work(&state);
    }
}

impl NativeOverlay {
    fn new(report: OverlayReport) -> Result<Self, OverlayError> {
        let id = NEXT.replace(NEXT.get() + 1);
        let watcher = Watcher::start(move |event| {
            // fails only without an event loop, when there is no overlay to tell
            drop(slint::invoke_from_event_loop(move || {
                with(id, |state| state.watched(event));
            }));
        })
        .map_err(|error| OverlayError(error.to_string()))?;
        let state = Rc::new(State {
            report,
            shown: RefCell::default(),
            at: Cell::new(None),
            opacity: Cell::new(100),
        });
        OVERLAYS.with_borrow_mut(|overlays| overlays.insert(id, state.clone()));
        Ok(Self {
            id,
            state,
            _watcher: watcher,
        })
    }
}

impl Drop for NativeOverlay {
    fn drop(&mut self) {
        OVERLAYS.with_borrow_mut(|overlays| overlays.remove(&self.id));
        self.hide();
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

fn size_of_window(window: isize) -> Option<(i32, i32)> {
    let rect = window_rect(window).ok()?;
    Some((rect.width, rect.height))
}

/// What Windows asks of the drawing now.
fn surroundings() -> Surroundings {
    let contrast = tt_win::system_colors::high_contrast().unwrap_or_else(|error| {
        tracing::debug!(%error, "high contrast not read");
        false
    });
    let contrast = contrast.then(|| {
        let colors = tt_win::system_colors::contrast_colors();
        let [window, text] = [colors.window, colors.text].map(|c| [c.r, c.g, c.b]);
        (window, text)
    });
    Surroundings {
        contrast,
        solid: !tt_win::backdrop::transparency_effects(),
    }
}

/// Changes only the rows that differ, so that only those are painted again.
fn set_items(ui: &OverlayPanel, items: Vec<OverlayItem>) {
    let model = ui.get_items();
    if model.row_count() != items.len() {
        ui.set_items(ModelRc::new(VecModel::from(items)));
        return;
    }
    for (at, item) in items.into_iter().enumerate() {
        if model.row_data(at).as_ref() != Some(&item) {
            model.set_row_data(at, item);
        }
    }
}

/// Puts `content` into the panel and gives the window the size it needs. Returns that size in
/// logical pixels.
pub(super) fn draw(ui: &OverlayPanel, content: &Content, surroundings: Surroundings) -> (f32, f32) {
    let scale = ui.window().scale_factor();
    let scene = compose_scene(content, surroundings, scale, &measure_text);
    let (data, items) = crate::overlay_surface!(&scene);
    ui.set_data(data);
    ui.set_k(scene.scale);
    ui.set_per_pixel(scene.outlined);
    set_items(ui, items);
    let size = (
        (scene.width * scene.scale).ceil(),
        (scene.height * scene.scale).ceil(),
    );
    ui.window().set_size(LogicalSize::new(size.0, size.1));
    size
}

/// The background wants a clear window.
fn wants_clear(content: &Content, surroundings: Surroundings) -> bool {
    surroundings.background(content.background) != OverlayBackground::Panel
}

/// The window's own alpha: high contrast and no transparency effects mean opaque.
fn window_percent(percent: u8, surroundings: Surroundings) -> u8 {
    if surroundings.contrast.is_some() || surroundings.solid {
        100
    } else {
        percent
    }
}

impl Shown {
    /// Brings the window's composition in line with what is drawn. A refusal falls back to
    /// the opaque panel.
    fn compose_window(&mut self, percent: u8) {
        let want = wants_clear(&self.content, self.surroundings);
        let percent = window_percent(percent, self.surroundings);
        let Some((style, _)) = self.style.as_mut() else {
            return;
        };
        match style.set_surface(want, percent) {
            Ok(clear) if clear == want => return,
            Ok(_) => tracing::warn!("per-pixel transparency refused, showing the panel"),
            Err(error) => tracing::warn!(%error, "overlay surface not set"),
        }
        if want {
            self.surroundings.solid = true;
            draw(&self.ui, &self.content, self.surroundings);
        }
    }
}

impl State {
    fn watched(&self, event: WatchEvent) {
        let event = match event {
            WatchEvent::Foreground(facts) => {
                self.raise();
                OverlayEvent::Foreground(front(facts))
            }
            WatchEvent::Locked(locked) => OverlayEvent::Locked(locked),
        };
        (self.report)(event);
    }

    /// Back above windows that became topmost since.
    fn raise(&self) {
        if let Some(Shown {
            style: Some((style, _)),
            ..
        }) = self.shown.borrow().as_ref()
            && let Err(error) = style.raise()
        {
            tracing::warn!(%error, "overlay not raised");
        }
    }

    /// Turns the panel into an overlay now that its native window exists.
    fn made(&self) {
        let outcome = 'setup: {
            let mut shown = self.shown.borrow_mut();
            let Some(shown) = shown.as_mut() else {
                return;
            };
            if shown.style.is_some() {
                return;
            }
            let Some(window) = handle(shown.ui.window()) else {
                break 'setup Err("no window handle".to_owned());
            };
            let clear = wants_clear(&shown.content, shown.surroundings);
            let percent = window_percent(self.opacity.get(), shown.surroundings);
            OverlayStyle::apply(window, percent, clear)
                .map_err(|error| error.to_string())
                .map(|style| {
                    if let Some(at) = self.at.get()
                        && let Err(error) = style.place(at)
                    {
                        tracing::warn!(%error, "overlay not placed");
                    }
                    let refused = clear && !style.per_pixel();
                    shown.style = Some((style, window));
                    if refused {
                        shown.compose_window(self.opacity.get());
                    }
                    shown.ui.window().request_redraw();
                    size_of_window(window)
                })
        };
        match outcome {
            Ok(Some(size)) => (self.report)(OverlayEvent::Sized(size)),
            Ok(None) => {}
            Err(error) => self.failed(&error),
        }
    }

    /// A window that is not an overlay would take clicks, so it goes.
    fn failed(&self, reason: &str) {
        tracing::error!(reason, "overlay window not set up");
        drop(self.shown.take());
        (self.report)(OverlayEvent::Failed);
    }

    /// The size changed by itself, as on a monitor of another DPI.
    fn resized(&self) {
        let size = match self.shown.borrow().as_ref() {
            Some(Shown {
                style: Some((_, window)),
                ..
            }) => size_of_window(*window),
            _ => None,
        };
        if let Some(size) = size {
            (self.report)(OverlayEvent::Sized(size));
        }
    }
}

/// A new hidden panel, shown where `state` wants it and styled once its window exists.
fn create(id: u64, state: &State, content: &Content) -> Result<Shown, slint::PlatformError> {
    let ui = create_tool_window(ToolWindow::Inactive, OverlayPanel::new)?;
    let surroundings = surroundings();
    draw(&ui, content, surroundings);
    if let Some(at) = state.at.get() {
        ui.window().set_position(PhysicalPosition::new(at.x, at.y));
    }
    ui.window().on_winit_window_event(move |_, event| {
        if matches!(event, WindowEvent::Resized(_)) {
            // not from here: the resize may be the caller's own
            drop(slint::invoke_from_event_loop(move || {
                with(id, |state| state.resized());
            }));
        }
        EventResult::Propagate
    });
    ui.show()?;
    let weak = ui.as_weak();
    let spawned = slint::spawn_local(async move {
        let Some(ui) = weak.upgrade() else {
            return;
        };
        match ui.window().winit_window().await {
            Ok(_) => with(id, |state| state.made()),
            Err(error) => with(id, |state| state.failed(&error.to_string())),
        }
    });
    // without its setup it must not stay; dropping it hides it
    let shown = Shown {
        style: None,
        ui,
        surroundings,
        content: content.clone(),
    };
    spawned.map_err(|error| slint::PlatformError::Other(error.to_string()))?;
    Ok(shown)
}

impl OverlayWindow for NativeOverlay {
    fn foreground(&mut self) -> Foreground {
        front(foreground_facts())
    }

    fn screens(&mut self) -> Vec<Screen> {
        let displays = tt_win::monitors::displays().unwrap_or_else(|error| {
            tracing::warn!(%error, "no monitors for the overlay");
            Vec::new()
        });
        displays
            .into_iter()
            .map(|display| Screen {
                path: display.id,
                bounds: display.monitor.bounds,
                dpi: display.monitor.dpi,
                primary: display.primary,
            })
            .collect()
    }

    fn show(&mut self, content: &Content) -> Result<(i32, i32), OverlayError> {
        let mut shown = self.state.shown.borrow_mut();
        let (shown, logical) = match shown.as_mut() {
            Some(shown) => {
                let changed = shown.content.background != content.background;
                if changed {
                    shown.surroundings = surroundings();
                }
                shown.content = content.clone();
                let logical = draw(&shown.ui, content, shown.surroundings);
                if changed {
                    shown.compose_window(self.state.opacity.get());
                }
                (shown, logical)
            }
            None => {
                let new = create(self.id, &self.state, content)
                    .map_err(|error| OverlayError(error.to_string()))?;
                let new = shown.insert(new);
                let logical = draw(&new.ui, content, new.surroundings);
                (new, logical)
            }
        };
        let scale = shown.ui.window().scale_factor();
        let estimate = (
            (logical.0 * scale).round() as i32,
            (logical.1 * scale).round() as i32,
        );
        let window = shown.style.as_ref().map(|(_, window)| *window);
        Ok(window.and_then(size_of_window).unwrap_or(estimate))
    }

    fn place(&mut self, at: Point) -> Result<(), OverlayError> {
        self.state.at.set(Some(at));
        match self.state.shown.borrow().as_ref() {
            Some(Shown {
                style: Some((style, _)),
                ..
            }) => style
                .place(at)
                .map_err(|error| OverlayError(error.to_string())),
            Some(shown) => {
                shown
                    .ui
                    .window()
                    .set_position(PhysicalPosition::new(at.x, at.y));
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn set_opacity(&mut self, percent: u8) -> Result<(), OverlayError> {
        self.state.opacity.set(percent);
        match self.state.shown.borrow().as_ref() {
            Some(Shown {
                style: Some((style, _)),
                surroundings,
                ..
            }) => style
                .set_opacity(window_percent(percent, *surroundings))
                .map_err(|error| OverlayError(error.to_string())),
            _ => Ok(()),
        }
    }

    fn hide(&mut self) {
        drop(self.state.shown.take());
    }
}

#[cfg(test)]
mod tests;
