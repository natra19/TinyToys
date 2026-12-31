//! The settings window: created when asked for, destroyed when closed.

use std::cell::Cell;
use std::rc::Rc;

use slint::winit_030::winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use slint::winit_030::winit::event::{ElementState, KeyEvent, WindowEvent};
use slint::winit_030::winit::keyboard::{Key, KeyLocation, NamedKey};
use slint::winit_030::winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use slint::winit_030::winit::platform::windows::{IconExtWindows, WindowAttributesExtWindows};
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::winit::window::{Icon, Theme as TitleTheme, WindowAttributes};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{CloseRequestResponse, ComponentHandle, Timer};
use tt_core::Modifiers;
use tt_core::settings::Theme;
use tt_ui::{ToolWindow, apply_theme, creating_tool_window, release_modifiers};
use tt_win::focus::Target;

use crate::app::App;
use crate::catalog::index_of;
use crate::controller::Controller;
use crate::recorder::Held;
use crate::sidebar_layout::{ESTIMATED_INSETS_96, PREFERRED_CLIENT, fit_window_to_work_area};
use crate::system::SystemRegistrar;
use crate::ui::{AppState, MainWindow, Tokens};
use crate::view::View;

pub(crate) struct SettingsWindow {
    pub(crate) window: MainWindow,
    pub(crate) view: View,
}

type Shell = Controller<SystemRegistrar>;

/// The logo in the exe's resources (see `build.rs`).
const ICON_RESOURCE: u16 = 1;
const BASE_DPI: u32 = 96;

/// Installed for every window of the app: the logo for the title bar and the taskbar, and the
/// styles of tool windows (notices, popups).
pub(crate) fn attributes(attributes: WindowAttributes) -> WindowAttributes {
    let attributes = with_logo(attributes);
    match creating_tool_window() {
        Some(ToolWindow::Active) => attributes.with_skip_taskbar(true),
        Some(ToolWindow::Inactive) => attributes.with_skip_taskbar(true).with_active(false),
        None => attributes,
    }
}

/// A window without an icon of its own would show the generic one. No window sets Slint's
/// `icon`, so Slint leaves these alone. A test binary has no resource, and then stays without.
fn with_logo(attributes: WindowAttributes) -> WindowAttributes {
    // the DPI where the window is likely to open: under the cursor
    let dpi = tt_win::window_style::cursor_position()
        .and_then(tt_win::window_style::monitor_at)
        .map_or(BASE_DPI, |monitor| monitor.dpi);
    let (title, taskbar) = icon_sides(dpi);
    let load = |side| Icon::from_resource(ICON_RESOURCE, Some(PhysicalSize::new(side, side))).ok();
    attributes
        .with_window_icon(load(title))
        .with_taskbar_icon(load(taskbar))
}

/// The sides of the title bar and the taskbar picture at this DPI, so that Windows takes the
/// image of that size from the resource and does not scale a larger one down.
fn icon_sides(dpi: u32) -> (u32, u32) {
    let side = |base: u32| (base * dpi + BASE_DPI / 2) / BASE_DPI;
    (side(16), side(32))
}

/// Initial size and minimum client bounds before the native window exists, refined once
/// Win32 reports actual non-client insets in `when_native`.
fn fit_before_show(window: &MainWindow) {
    let Ok(monitor) =
        tt_win::window_style::cursor_position().and_then(tt_win::window_style::monitor_at)
    else {
        return;
    };
    let scale = (monitor.dpi as f32 / BASE_DPI as f32).max(0.5);
    window.set_scale_factor(scale);
    let est_insets = (
        (ESTIMATED_INSETS_96.0 as f32 * scale).round() as i32,
        (ESTIMATED_INSETS_96.1 as f32 * scale).round() as i32,
    );
    let fit = fit_window_to_work_area(
        monitor.work,
        scale,
        est_insets,
        (monitor.work.x, monitor.work.y),
        PREFERRED_CLIENT,
        false,
    );
    window.set_min_client_width(fit.min_client.0);
    window.set_min_client_height(fit.min_client.1);
    if let Some((w, h)) = fit.client {
        window.window().set_size(slint::LogicalSize::new(w, h));
    }
}

/// Queries the monitor containing the native window (falling back to the cursor monitor).
fn window_monitor(window: &MainWindow) -> Option<tt_win::window_style::Monitor> {
    let center = window
        .window()
        .with_winit_window(|native| {
            let pos = native.outer_position().ok()?;
            let size = native.outer_size();
            Some(tt_win::window_style::Point {
                x: pos.x + (size.width as i32) / 2,
                y: pos.y + (size.height as i32) / 2,
            })
        })
        .flatten();
    center
        .and_then(|pt| tt_win::window_style::monitor_at(pt).ok())
        .or_else(|| {
            tt_win::window_style::cursor_position()
                .and_then(tt_win::window_style::monitor_at)
                .ok()
        })
}

/// Clamps outer bounds to the monitor work area using actual non-client insets, relaxes
/// affected minimums when the work area is smaller than 720x480, and preserves a restored
/// size when it fits.
fn clamp_native_window(window: &MainWindow) {
    let Some(monitor) = window_monitor(window) else {
        return;
    };
    let _ = window.window().with_winit_window(|native| {
        if native.is_minimized() == Some(true) {
            return;
        }
        let scale = (native.scale_factor() as f32).max(0.5);
        window.set_scale_factor(scale);
        let inner = native.inner_size();
        let outer = native.outer_size();
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let insets = (
            outer.width.saturating_sub(inner.width) as i32,
            outer.height.saturating_sub(inner.height) as i32,
        );
        let pos = native
            .outer_position()
            .map(|p| (p.x, p.y))
            .unwrap_or((monitor.work.x, monitor.work.y));
        let client = (inner.width as f32 / scale, inner.height as f32 / scale);
        let fit = fit_window_to_work_area(
            monitor.work,
            scale,
            insets,
            pos,
            client,
            native.is_maximized(),
        );
        window.set_min_client_width(fit.min_client.0);
        window.set_min_client_height(fit.min_client.1);
        native.set_min_inner_size(Some(LogicalSize::new(
            f64::from(fit.min_client.0),
            f64::from(fit.min_client.1),
        )));
        if let Some((w, h)) = fit.client {
            let _ = native.request_inner_size(LogicalSize::new(f64::from(w), f64::from(h)));
        }
        if let Some((x, y)) = fit.outer_pos {
            native.set_outer_position(PhysicalPosition::new(x, y));
        }
    });
}

fn clamp_later(window: &MainWindow) {
    let weak = window.as_weak();
    Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(window) = weak.upgrade() {
            clamp_native_window(&window);
        }
    });
}

pub(crate) fn create(app: &Rc<App>) -> Result<SettingsWindow, slint::PlatformError> {
    let window = MainWindow::new()?;
    let view = match app.controller.try_borrow_mut() {
        Ok(mut controller) => View::new(&window, &mut controller),
        Err(_) => return Err("the app is busy".into()),
    };
    wire(&window, app);
    watch_keys(&window, app);
    crate::pages::wire(&window, app);
    let weak = Rc::downgrade(app);
    on_close(&window, move || {
        let weak = weak.clone();
        // the window cannot be dropped from inside its own callback
        Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(app) = weak.upgrade() {
                app.close_settings();
            }
        });
    });
    fit_before_show(&window);
    window.show()?;
    // emoji for the text fields arrive as two halves
    when_native(window.clone_strong(), |window, handle| {
        clamp_native_window(window);
        tt_win::dpi_drag::keep_steady_when_dragged(handle);
        // Alt+Space or Alt+Shift+letter typed into the shortcut recorder stays a shortcut
        if !tt_win::block_key_menu(handle) {
            tracing::warn!("Alt+Space may open the window menu");
        }
        let typer = tt_ui::char_typer(window);
        if let Err(error) = tt_win::text_input::join_surrogates(handle, typer) {
            tracing::warn!(%error, "emoji may not be typed into the settings window");
        }
    });
    Ok(SettingsWindow { window, view })
}

/// Alt+F4 and the title bar hide the window; `closed` runs before that.
fn on_close(window: &MainWindow, closed: impl Fn() + 'static) {
    let weak = window.as_weak();
    window.window().on_close_requested(move || {
        if let Some(window) = weak.upgrade() {
            release_modifiers(window.window());
        }
        closed();
        CloseRequestResponse::HideWindow
    });
}

/// Colours of the page and of the title bar.
pub(crate) fn apply(window: &MainWindow, choice: Theme) {
    let theme = crate::theme::current(choice);
    apply_theme!(window, &theme);
    let title = if theme.dark {
        TitleTheme::Dark
    } else {
        TitleTheme::Light
    };
    // not there before the event loop made the native window; `focus` applies it again
    let _ = window
        .window()
        .with_winit_window(|native| native.set_theme(Some(title)));
}

pub(crate) fn is_front(window: &MainWindow) -> bool {
    let minimized = window
        .window()
        .with_winit_window(|native| native.is_minimized() == Some(true))
        .unwrap_or(false);
    if minimized {
        return false;
    }
    native_handle(window.window())
        .and_then(Target::from_window)
        .is_some_and(|target| target.is_foreground())
}

pub(crate) fn focus(window: &MainWindow, choice: Theme, mut previous: Option<Target>) {
    window.window().set_minimized(false);
    apply(window, choice);
    clamp_later(window);
    // not winit's `focus_window`: it injects an Alt press into the user's keyboard to get the
    // foreground, and that Alt can stay down. `flyout::take` also dismisses an open Start menu
    // or other shell flyout before taking the keyboard.
    let focused = native_handle(window.window())
        .is_some_and(|handle| tt_win::flyout::take(handle, &mut previous));
    if !focused {
        tracing::warn!("the settings window did not come to the front");
    }
}

/// Runs `run` with the `HWND` once the event loop has made the native window. A zero timer is
/// not enough: after an event from another thread, timers run before windows are made.
pub(crate) fn when_native<T: ComponentHandle + 'static>(
    component: T,
    run: impl FnOnce(&T, isize) + 'static,
) {
    let spawned = slint::spawn_local(async move {
        let made = component.window().winit_window().await;
        match made.ok().and_then(|_| native_handle(component.window())) {
            Some(handle) => run(&component, handle),
            None => tracing::error!("a window has no native handle"),
        }
    });
    if let Err(error) = spawned {
        tracing::error!(%error, "a window was not set up");
    }
}

/// The `HWND`, once the event loop has made the native window.
pub(crate) fn native_handle(window: &slint::Window) -> Option<isize> {
    window
        .with_winit_window(
            |native| match native.window_handle().map(|handle| handle.as_raw()) {
                Ok(RawWindowHandle::Win32(handle)) => Some(handle.hwnd.get()),
                _ => None,
            },
        )
        .flatten()
}

fn wire(window: &MainWindow, app: &Rc<App>) {
    let state = window.global::<AppState>();
    wire_tools(&state, app);
    wire_general(&state, app);
    wire_recording(&state, app);
}

/// Every callback changes the controller, then the app redraws.
macro_rules! connect {
    ($state:ident, $app:ident, $setter:ident, |$controller:ident $(, $arg:ident : $type:ty)*| $body:expr) => {{
        let weak = Rc::downgrade($app);
        $state.$setter(move |$($arg: $type),*| {
            if let Some(app) = weak.upgrade() {
                app.change(move |$controller: &mut Shell| {
                    // whatever else the user does ends the recording of a shortcut
                    $controller.cancel_recording();
                    $body
                });
            }
        });
    }};
}

fn wire_tools(state: &AppState<'_>, app: &Rc<App>) {
    connect!(state, app, on_toggle_tool, |c, tool: i32, on: bool| {
        if let Some(module) = usize::try_from(tool)
            .ok()
            .and_then(|at| crate::catalog::TOOLS.get(at))
        {
            c.set_enabled(*module, on);
        }
    });
    connect!(state, app, on_toggle_shell, |c, index: i32, on: bool| {
        let action = match index {
            0 => Some(crate::shell::ShellAction::QuickAccess),
            1 => Some(crate::shell::ShellAction::WindowSwitcher),
            _ => None,
        };
        if let Some(action) = action {
            c.set_shell_enabled(action, on);
        }
    });
    connect!(state, app, on_record, |c, action: slint::SharedString| {
        if let Some(index) = index_of(&action) {
            c.start_recording(index);
        }
    });
    connect!(state, app, on_clear, |c, action: slint::SharedString| {
        if let Some(index) = index_of(&action) {
            c.clear_hotkey(index);
        }
    });
    connect!(state, app, on_reset, |c, action: slint::SharedString| {
        if let Some(index) = index_of(&action) {
            c.reset_hotkey(index);
        }
    });
    connect!(
        state,
        app,
        on_search_edited,
        |c, text: slint::SharedString| c.set_search(&text)
    );
    connect!(state, app, on_filter_attention, |c, on: bool| c
        .set_attention_only(on));
}

fn wire_general(state: &AppState<'_>, app: &Rc<App>) {
    connect!(state, app, on_choose_theme, |c, at: i32| c.set_theme(
        match at {
            1 => Theme::Light,
            2 => Theme::Dark,
            _ => Theme::System,
        }
    ));
    connect!(state, app, on_set_start_with_windows, |c, on: bool| c
        .set_start_with_windows(on));
    connect!(state, app, on_set_play_sounds, |c, on: bool| c
        .set_play_sounds(on));
    connect!(state, app, on_reset_settings, |c| c.reset_all());
    connect!(state, app, on_answer_windows_keys, |c, on: bool| c
        .answer_windows_keys(on));
    connect!(state, app, on_dismiss_windows_keys, |c| c
        .dismiss_windows_keys_prompt());
    let weak = Rc::downgrade(app);
    state.on_open_settings_folder(move || {
        if let Some(app) = weak.upgrade() {
            app.open_settings_folder();
        }
    });
    state.on_open_source(crate::app::open_source);
}

fn wire_recording(state: &AppState<'_>, app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    state.on_cancel_recording(move || {
        if let Some(app) = weak.upgrade() {
            app.change(Shell::cancel_recording);
        }
    });
    let weak = Rc::downgrade(app);
    state.on_capture_keys(move |on| {
        if let Some(app) = weak.upgrade() {
            app.change(move |controller| controller.set_capturing(on));
        }
    });
}

/// Reads key presses below Slint while the shortcut editor records: Slint reports the typed
/// text, a hotkey needs the key.
fn watch_keys(window: &MainWindow, app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    // followed even while nothing records: a modifier may go down before the recording starts
    let mut held = Held::default();
    let shown = window.as_weak();
    let last_monitor: Rc<Cell<Option<(tt_win::window_style::Rect, u32)>>> =
        Rc::new(Cell::new(None));
    let was_minimized = Rc::new(Cell::new(false));
    window.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::ModifiersChanged(modifiers) => held.changed(modifiers.state()),
            WindowEvent::KeyboardInput { event, .. } => held.key(
                &event.key_without_modifiers(),
                event.state == ElementState::Pressed,
            ),
            WindowEvent::Focused(false) => held = Held::default(),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                if let Some(window) = shown.upgrade() {
                    window.set_scale_factor(*scale_factor as f32);
                    clamp_later(&window);
                }
            }
            WindowEvent::Moved(_) => {
                if let Some(window) = shown.upgrade()
                    && let Some(monitor) = window_monitor(&window)
                {
                    let key = (monitor.work, monitor.dpi);
                    let prev = last_monitor.replace(Some(key));
                    if prev.is_some_and(|old| old != key) {
                        clamp_later(&window);
                    }
                }
            }
            WindowEvent::Resized(size) => {
                let minimized = size.width == 0 || size.height == 0;
                let restored = was_minimized.replace(minimized) && !minimized;
                if let Some(window) = shown.upgrade() {
                    crate::pages::awake::window_resized(&window, size.width, size.height);
                    if restored {
                        clamp_later(&window);
                    }
                }
            }
            _ => {}
        }
        let Some(app) = weak.upgrade() else {
            return EventResult::Propagate;
        };
        let (recording, capturing) = app
            .controller
            .try_borrow()
            .map_or((false, false), |c| (c.is_recording(), c.is_capturing()));
        match event {
            WindowEvent::Focused(false) if recording => {
                change_later(&app, Shell::cancel_recording);
                EventResult::Propagate
            }
            // what was copied meanwhile can change what the pages show
            WindowEvent::Focused(true) => {
                change_later(&app, |_| {});
                EventResult::Propagate
            }
            WindowEvent::KeyboardInput { event, .. } if capturing => {
                record(&app, held.modifiers(), event)
            }
            _ => EventResult::Propagate,
        }
    });
}

fn record(app: &Rc<App>, held: Modifiers, event: &KeyEvent) -> EventResult {
    let logical = event.key_without_modifiers();
    // Tab, Shift+Tab and Escape keep their meaning in the editor
    let editor_key = matches!(logical, Key::Named(NamedKey::Tab | NamedKey::Escape));
    if editor_key && (held == Modifiers::NONE || held == Modifiers::SHIFT) {
        return EventResult::Propagate;
    }
    let pressed = event.state == ElementState::Pressed && !event.repeat;
    if !pressed || crate::recorder::is_modifier(&logical) {
        change_later(app, move |controller| controller.key_input(held, None));
    } else {
        // the number pad has its own key codes, which a hotkey does not offer
        let key = (event.location != KeyLocation::Numpad)
            .then(|| crate::recorder::key_of(&logical, event.physical_key))
            .flatten();
        match key {
            Some(key) => change_later(app, move |c| c.key_input(held, Some(key))),
            None => change_later(app, Shell::unsupported_key),
        }
    }
    EventResult::PreventDefault
}

/// Redrawing calls back into the native window, so it waits until the event has been handled.
fn change_later(app: &Rc<App>, run: impl FnOnce(&mut Shell) + 'static) {
    let weak = Rc::downgrade(app);
    Timer::single_shot(std::time::Duration::ZERO, move || {
        if let Some(app) = weak.upgrade() {
            app.change(run);
        }
    });
}

#[cfg(test)]
pub(crate) mod shell_tests;
#[cfg(test)]
mod tests;
