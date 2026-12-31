//! Where the popup appears and how it gets the keyboard.

use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::winit::event::{ElementState, WindowEvent};
use slint::winit_030::winit::platform::windows::WindowExtWindows;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, PhysicalPosition, Timer};
use tt_win::focus::Target;
use tt_win::window_style::{
    Monitor, Point, Rect, cursor_position, monitor_at, move_window, set_tool_window, window_rect,
};

use super::shared::Shared;
use super::ui::{PasteWindow, Tokens};
use super::{CloseReason, PopupError};

/// Logical pixels.
const WIDTH: f32 = 400.0;
const HEIGHT: f32 = 440.0;
/// From the cursor, and the least distance from the edges of the work area.
const GAP: f32 = 8.0;
/// The native window is made by the event loop shortly after `show`.
const HANDLE_TRIES: u32 = 100;
const HANDLE_WAIT: Duration = Duration::from_millis(5);

/// Below and right of the cursor, inside the work area, in physical pixels.
fn placement(cursor: Point, monitor: &Monitor) -> Rect {
    let scale = monitor.dpi as f32 / 96.0;
    let px = |logical: f32| (logical * scale).round() as i32;
    let gap = px(GAP);
    let area = Rect {
        x: monitor.work.x + gap,
        y: monitor.work.y + gap,
        width: monitor.work.width - 2 * gap,
        height: monitor.work.height - 2 * gap,
    };
    Rect {
        x: cursor.x + gap,
        y: cursor.y + gap,
        width: px(WIDTH),
        height: px(HEIGHT),
    }
    .clamped_to(area)
}

pub(super) fn native_handle(window: &slint::Window) -> Option<isize> {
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
fn frost(ui: &PasteWindow, window: isize, apply: impl FnOnce(isize, bool) -> bool) {
    let tokens = ui.global::<Tokens<'_>>();
    tokens.set_glass(apply(window, tokens.get_dark()));
}

/// Shows the popup at its place. The native window is made hidden by the event loop, so that
/// the backdrop is there before the first frame; styling and focus follow.
pub(super) fn present(shared: &Rc<Shared>) -> Result<(), PopupError> {
    let cursor = cursor_position()?;
    let at = placement(cursor, &monitor_at(cursor)?);
    watch_focus(shared);
    let window = shared.window();
    window.set_position(PhysicalPosition::new(at.x, at.y));
    let ui = shared.component().clone_strong();
    let weak = Rc::downgrade(shared);
    slint::spawn_local(async move {
        let made = ui.window().winit_window().await;
        // closed or dropped meanwhile
        let Some(shared) = weak.upgrade().filter(|shared| !shared.is_closed()) else {
            return;
        };
        if let Some(handle) = made.ok().and_then(|_| native_handle(ui.window())) {
            frost(&ui, handle, tt_win::backdrop::apply);
        }
        if let Err(error) = shared.window().show() {
            tracing::warn!(%error, "popup not shown");
            shared.close(CloseReason::NoFocus);
            return;
        }
        shared.grab_focus();
        take_focus_later(&shared, at, HANDLE_TRIES);
    })
    .map(drop)
    .map_err(|error| slint::PlatformError::Other(error.to_string()))?;
    Ok(())
}

fn watch_focus(shared: &Rc<Shared>) {
    let weak = Rc::downgrade(shared);
    let mut had_focus = false;
    shared.window().on_winit_window_event(move |_, event| {
        match event {
            WindowEvent::Focused(true) => had_focus = true,
            // a click anywhere, also where nothing reacts to it
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                ..
            } => {
                if let Some(shared) = weak.upgrade() {
                    shared.touched();
                }
            }
            WindowEvent::Focused(false) if had_focus => {
                let weak = weak.clone();
                // the window must not be hidden from inside its own event
                Timer::single_shot(Duration::ZERO, move || {
                    if let Some(shared) = weak.upgrade() {
                        shared.close(CloseReason::FocusLost);
                    }
                });
            }
            _ => {}
        }
        EventResult::Propagate
    });
}

fn take_focus_later(shared: &Rc<Shared>, at: Rect, tries: u32) {
    let weak = Rc::downgrade(shared);
    Timer::single_shot(HANDLE_WAIT, move || {
        let Some(shared) = weak.upgrade() else {
            return;
        };
        if shared.is_closed() {
            return;
        }
        match native_handle(shared.window()) {
            Some(handle) => take_focus(&shared, handle, at),
            None if tries > 0 => take_focus_later(&shared, at, tries - 1),
            None => shared.close(CloseReason::NoFocus),
        }
    });
}

fn take_focus(shared: &Shared, handle: isize, at: Rect) {
    // emoji for the search field arrive as two halves
    let typer = tt_ui::char_typer(shared.component());
    if let Err(error) = tt_win::text_input::join_surrogates(handle, typer) {
        tracing::warn!(%error, "emoji may not be typed into the popup");
    }
    // no Alt+Tab entry (the window style); the taskbar flag repeats what the app set at creation,
    // for a host without that hook
    shared
        .window()
        .with_winit_window(|native| native.set_skip_taskbar(true));
    if let Err(error) = set_tool_window(handle) {
        tracing::warn!(%error, "popup not styled");
    }
    // the size is wrong when the window was first made for another monitor's scale
    if window_rect(handle).is_ok_and(|now| now != at)
        && let Err(error) = move_window(handle, at)
    {
        tracing::warn!(%error, "popup not placed");
    }
    tt_win::backdrop::keep_material(handle);
    // not winit's `focus_window`: it injects an Alt press that can stay down
    if !Target::from_window(handle).is_some_and(|target| target.activate()) {
        tracing::warn!("the popup did not get the keyboard");
        shared.close(CloseReason::NoFocus);
        return;
    }
    // the clipboard history can only be read by the app in focus
    shared.focused();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(x: i32, dpi: u32) -> Monitor {
        let work = Rect {
            x,
            y: 0,
            width: 1920,
            height: 1040,
        };
        Monitor {
            work,
            bounds: work,
            dpi,
        }
    }

    #[test]
    fn takes_the_glass_it_is_given_and_drops_it_again() {
        i_slint_backend_testing::init_no_event_loop();
        let ui = PasteWindow::new().expect("window");
        let tokens = ui.global::<Tokens<'_>>();
        tokens.set_dark(true);
        frost(&ui, 7, |window, dark| window == 7 && dark);
        assert!(tokens.get_glass());
        frost(&ui, 7, |_, _| false);
        assert!(!tokens.get_glass());
    }

    #[test]
    fn opens_beside_the_cursor_at_the_monitors_scale() {
        let at = placement(Point { x: 2000, y: 100 }, &monitor(1920, 144));
        assert_eq!((at.x, at.y, at.width, at.height), (2012, 112, 600, 660));
    }

    #[test]
    fn stays_inside_the_work_area() {
        let at = placement(Point { x: 1919, y: 1079 }, &monitor(0, 96));
        assert_eq!((at.x + at.width, at.y + at.height), (1912, 1032));
        let at = placement(Point { x: -50, y: -50 }, &monitor(0, 96));
        assert_eq!((at.x, at.y), (8, 8));
    }
}
