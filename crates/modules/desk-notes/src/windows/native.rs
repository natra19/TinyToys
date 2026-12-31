//! What a frameless note needs from Win32, through winit and `tt-win`.

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::platform::windows::{Color, CornerPreference, WindowExtWindows};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::{Theme, WindowButtons};
use tt_win::focus::Target;
use tt_win::window_style::set_tool_window;

/// The `HWND`, once the event loop has made the native window.
pub(super) fn handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

/// Lets emoji and other characters outside the basic plane reach the window's text fields.
pub(super) fn join_surrogates<T: ComponentHandle + 'static>(ui: &T, handle: isize) {
    if let Err(error) = tt_win::text_input::join_surrogates(handle, tt_ui::char_typer(ui)) {
        tracing::warn!(%error, "emoji may not be typed into this window");
    }
}

/// Runs `run` with the `HWND` once the event loop has made the native window.
pub(super) fn when_made<T: ComponentHandle + 'static>(
    component: T,
    run: impl FnOnce(&T, isize) + 'static,
) {
    // no event loop in the component tests: the window is never made there
    let spawned = slint::spawn_local(async move {
        let made = component.window().winit_window().await;
        match made.ok().and_then(|_| handle(component.window())) {
            Some(handle) => {
                tt_win::dpi_drag::keep_steady_when_dragged(handle);
                run(&component, handle);
            }
            None => tracing::warn!("a note window has no native handle"),
        }
    });
    if let Err(error) = spawned {
        tracing::debug!(%error, "a note window was not set up");
    }
}

/// No taskbar button, no Alt+Tab entry, round corners, a shadow and no Aero Snap maximising.
/// winit rewrites the styles when the window level changes, so this is applied again then.
pub(super) fn dress(window: &slint::Window, dark: bool, edge: slint::Color) {
    window.with_winit_window(|native| {
        // the line DWM draws along a frameless window, and the theme of its shadow
        native.set_theme(Some(theme(dark)));
        let edge = Color::from_rgb(edge.red(), edge.green(), edge.blue());
        native.set_border_color(Some(edge));
        native.set_title_background_color(Some(edge));
        native.set_skip_taskbar(true);
        native.set_corner_preference(CornerPreference::Round);
        native.set_undecorated_shadow(true);
        native.set_enabled_buttons(WindowButtons::CLOSE);
    });
    if let Some(handle) = handle(window)
        && let Err(error) = set_tool_window(handle)
    {
        tracing::warn!(%error, "a note window was not styled");
    }
}

fn theme(dark: bool) -> Theme {
    if dark { Theme::Dark } else { Theme::Light }
}

/// The colours of a title bar that Windows draws.
pub(super) fn title_bar(window: &slint::Window, dark: bool) {
    window.with_winit_window(|native| native.set_theme(Some(theme(dark))));
}

/// Lets the system move the window with the pressed mouse.
pub(super) fn drag(window: &slint::Window) {
    window.with_winit_window(|native| {
        if let Err(error) = native.drag_window() {
            tracing::warn!(%error, "a note was not dragged");
        }
    });
}

/// Not winit's `focus_window`: it injects an Alt press that can stay down.
pub(super) fn activate(window: &slint::Window) {
    if let Some(handle) = handle(window)
        && !Target::from_window(handle).is_some_and(|target| target.activate())
    {
        tracing::warn!("a note window did not get the keyboard");
    }
}

pub(super) fn is_foreground(window: &slint::Window) -> bool {
    handle(window)
        .and_then(Target::from_window)
        .is_some_and(|target| target.is_foreground())
}
