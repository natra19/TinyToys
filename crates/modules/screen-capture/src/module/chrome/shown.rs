//! A window of the chrome on screen: placed in physical pixels, kept out of captures, and
//! gone when dropped.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::winit::event::WindowEvent;
use slint::winit_030::{EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, Timer};
use tt_core::capture::Rect;

use super::Send;
use crate::overlay::Event;

pub(super) fn move_to(window: &slint::Window, at: Rect) {
    window.set_position(slint::PhysicalPosition::new(at.origin.x, at.origin.y));
}

/// Clamps the window into `work` after a scale or size change, so that it never runs off a
/// scaled monitor. `work` is read each time: a window that follows the pointer or the selection
/// to another monitor must not be pulled back to the first one (it would flicker between them).
pub(super) fn keep_in_work_live<T: ComponentHandle + 'static>(component: &T, work: Rc<Cell<Rect>>) {
    let weak = component.as_weak();
    component.window().on_winit_window_event(move |_, event| {
        if matches!(
            event,
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Resized(_)
        ) {
            let weak = weak.clone();
            let work = Rc::clone(&work);
            Timer::single_shot(Duration::ZERO, move || {
                let area = work.get();
                if area.is_empty() {
                    return;
                }
                if let Some(component) = weak.upgrade() {
                    let win = component.window();
                    let pos = win.position();
                    let size = win.size();
                    let current = Rect {
                        origin: tt_core::capture::Point { x: pos.x, y: pos.y },
                        width: size.width,
                        height: size.height,
                    };
                    let clamped = current.clamped_into(area);
                    if clamped.origin != current.origin {
                        win.set_position(slint::PhysicalPosition::new(
                            clamped.origin.x,
                            clamped.origin.y,
                        ));
                    }
                }
            });
        }
        EventResult::Propagate
    });
}

/// Shows a window and, once it exists, keeps it on top, out of captures and tells the overlay.
pub(super) fn reveal<T: ComponentHandle + 'static>(component: &T, at: Rect, send: &Send) {
    move_to(component.window(), at);
    if let Err(error) = component.show() {
        tracing::warn!(%error, "a capture window was not shown");
        return;
    }
    let send = send.clone();
    crate::native::when_made(component, move |component, handle| {
        move_to(component.window(), at);
        let styled = tt_win::window_style::exclude_from_capture(handle)
            .and_then(|()| tt_win::window_style::set_topmost(handle, true));
        if let Err(error) = styled {
            tracing::debug!(%error, "a capture window keeps its defaults");
        }
        send(Event::Companions);
    });
}

/// The overlay's window, shared by every window of the chrome.
pub(super) type Home = Rc<std::cell::Cell<isize>>;

/// A window of one part of the chrome and what it shows.
pub(super) struct Shown<T: ComponentHandle, M> {
    pub(super) window: T,
    pub(super) model: M,
    pub(super) home: Home,
}

impl<T: ComponentHandle, M> Drop for Shown<T, M> {
    fn drop(&mut self) {
        // A window that goes while it has the keyboard would leave it to another program, and
        // the capture would close for the lost focus.
        let own = crate::native::handle(self.window.window());
        let front = tt_win::focus::Target::foreground().map(|t| t.id());
        if own.is_some()
            && own == front
            && let Some(home) = tt_win::focus::Target::from_window(self.home.get())
        {
            home.activate();
        }
        // Hiding fails only without an event loop.
        let _ = self.window.hide();
    }
}
