//! The Win32 side of the recording windows: placing, leaving them out of captures and the
//! shortcuts.

use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use tt_core::capture::Rect;
use tt_win::hotkeys::{Hotkey, HotkeyError};
use tt_win::input::Modifiers;
use tt_win::system_window::{SystemEvent, SystemWindow};
use tt_win::window_style;

use super::super::session::{Message, Post};
use crate::flow::Monitor;

/// The title of the window that gets the shortcuts: not the one a second start looks for.
const KEYS_WINDOW: &str = "TinyToys_RecordingKeys";

/// Physical pixels of a logical size on a monitor.
pub(super) fn physical(width: f32, height: f32, monitor: Monitor) -> (u32, u32) {
    let scale = monitor.dpi as f32 / 96.0;
    (
        (width * scale).round() as u32,
        (height * scale).round() as u32,
    )
}

pub(super) fn move_to(window: &slint::Window, at: Rect) {
    window.set_position(PhysicalPosition::new(at.origin.x, at.origin.y));
    window.set_size(PhysicalSize::new(at.width, at.height));
}

/// Shows a window at its place and keeps it on top and out of the video; `after` hears
/// whether Windows could do the latter. Returns `false` when the window could not be shown.
pub(super) fn settle<T: ComponentHandle + 'static>(
    component: &T,
    at: Rect,
    after: impl FnOnce(&T, isize, bool) + 'static,
) -> bool {
    move_to(component.window(), at);
    if let Err(error) = component.show() {
        tracing::warn!(%error, "a recording window was not shown");
        return false;
    }
    crate::native::when_made(component, move |component, handle| {
        move_to(component.window(), at);
        let excluded = window_style::exclude_from_capture(handle);
        if let Err(error) = window_style::set_topmost(handle, true) {
            tracing::debug!(%error, "a recording window keeps its layer");
        }
        after(component, handle, excluded.is_ok());
    });
    true
}

/// The frame never takes a click or the keyboard.
pub(super) fn click_through<T: ComponentHandle>(component: &T, handle: isize) {
    use slint::winit_030::WinitWindowAccessor;
    let styled =
        window_style::set_no_activate(handle).and_then(|()| window_style::set_tool_window(handle));
    if let Err(error) = styled {
        tracing::debug!(%error, "the recording frame was not styled");
    }
    component.window().with_winit_window(|native| {
        if let Err(error) = native.set_cursor_hittest(false) {
            tracing::debug!(%error, "the recording frame takes clicks");
        }
    });
}

/// A hidden window with shortcuts that live as long as this does.
pub(super) struct Keys {
    hotkeys: Vec<Hotkey>,
    window: SystemWindow,
}

impl Keys {
    pub(super) fn new(post: &Post, message: fn(i32) -> Option<Message>) -> Option<Self> {
        let post = post.clone();
        let window = SystemWindow::new(KEYS_WINDOW, move |event| {
            if let SystemEvent::Hotkey(id) = event
                && let Some(message) = message(id)
            {
                post(message);
            }
        });
        match window {
            Ok(window) => Some(Self {
                hotkeys: Vec::new(),
                window,
            }),
            Err(error) => {
                tracing::warn!(%error, "no window for the recording shortcuts");
                None
            }
        }
    }

    /// `false` when it could not be had.
    pub(super) fn add(&mut self, id: i32, modifiers: Modifiers, key: u16) -> bool {
        match self.window.register_hotkey(id, modifiers, key) {
            Ok(hotkey) => {
                self.hotkeys.push(hotkey);
                true
            }
            Err(HotkeyError::Taken) => false,
            Err(error) => {
                tracing::warn!(%error, "a recording shortcut was not registered");
                false
            }
        }
    }
}
