//! The native window: its size and place, the keyboard, the title bar, being minimized. In
//! tests there is no native window and every call does nothing.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::Theme;
use slint::winit_030::{EventResult, winit::event::WindowEvent};
use slint::{ComponentHandle, LogicalSize, PhysicalPosition};
use tt_win::focus::Target;
use tt_win::window_style::{cursor_position, monitor_at};

use crate::ui::PerfWindow;

#[derive(Default)]
pub(crate) struct Native {
    /// Had the keyboard before this window opened.
    previous: RefCell<Option<Target>>,
    /// The logical size given on a screen that may be smaller than asked.
    placed: Rc<Cell<Option<(u16, u16)>>>,
}

pub(crate) fn handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

/// Lets emoji be typed into the filter box (see `tt_win::text_input`).
fn join_surrogates(ui: &PerfWindow) {
    if let Some(handle) = handle(ui.window())
        && let Err(error) = tt_win::text_input::join_surrogates(handle, tt_ui::char_typer(ui))
    {
        tracing::warn!(%error, "characters in two halves are not joined");
    }
}

/// Not winit's `focus_window`: it injects an Alt press that can stay down.
pub(crate) fn activate(window: &slint::Window) {
    if let Some(handle) = handle(window)
        && !Target::from_window(handle).is_some_and(|target| target.activate())
    {
        tracing::warn!("Performance did not get the keyboard");
    }
}

pub(crate) fn has_keyboard(window: &slint::Window) -> bool {
    handle(window)
        .and_then(Target::from_window)
        .is_some_and(|target| target.is_foreground())
}

pub(crate) fn title_theme(window: &slint::Window, dark: bool) {
    let theme = if dark { Theme::Dark } else { Theme::Light };
    window.with_winit_window(|native| native.set_theme(Some(theme)));
}

/// What the window hears from Windows that Slint does not tell.
pub(crate) enum Signal {
    /// It may have been minimized or restored.
    Minimized(bool),
    Modifiers {
        control: bool,
        alt: bool,
    },
    Focused(bool),
    Dropped(PathBuf),
}

/// Calls `told` for each of these events. A window has one such hook.
pub(crate) fn watch(window: &slint::Window, told: impl Fn(Signal) + 'static) {
    window.on_winit_window_event(move |window, event| {
        match event {
            WindowEvent::ModifiersChanged(modifiers) => told(Signal::Modifiers {
                control: modifiers.state().control_key(),
                alt: modifiers.state().alt_key(),
            }),
            WindowEvent::Focused(focused) => told(Signal::Focused(*focused)),
            WindowEvent::DroppedFile(path) => told(Signal::Dropped(path.clone())),
            _ => {}
        }
        if matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::Focused(_) | WindowEvent::Occluded(_)
        ) && let Some(minimized) = window
            .with_winit_window(|native| native.is_minimized())
            .flatten()
        {
            told(Signal::Minimized(minimized));
        }
        EventResult::Propagate
    });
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

impl Native {
    /// Before the window opens.
    pub(crate) fn remember_focus(&self) {
        // the hidden window behind the tray menu is not somewhere to go back to
        *self.previous.borrow_mut() = Target::foreground().filter(Target::is_visible);
    }

    pub(crate) fn return_focus(&self) {
        if let Some(previous) = self.previous.borrow_mut().take() {
            previous.activate();
        }
    }

    pub(crate) fn placed(&self) -> Option<(u16, u16)> {
        self.placed.get()
    }

    /// Sizes, places and themes the shown window and gives it the keyboard.
    pub(crate) fn present(&self, ui: &PerfWindow, size: (u16, u16), dark: bool) {
        // without a native window (tests) only the size is set
        ui.window()
            .set_size(LogicalSize::new(f32::from(size.0), f32::from(size.1)));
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
                if let Some(handle) = handle(ui.window()) {
                    tt_win::dpi_drag::keep_steady_when_dragged(handle);
                }
                join_surrogates(&ui);
                activate(ui.window());
            }
        });
        if let Err(error) = spawned {
            tracing::debug!(%error, "Performance window not placed");
        }
    }
}
