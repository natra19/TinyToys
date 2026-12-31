//! The native handle of a Slint window.

use std::ops::Deref;

use slint::ComponentHandle;
use slint::winit_030::WinitWindowAccessor;
use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// The `HWND`, once the event loop has made the native window.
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

/// Runs `run` with the `HWND` once the native window exists. Holds no strong reference, so
/// a window dropped meanwhile stays dropped.
pub(crate) fn when_made<T: ComponentHandle + 'static>(
    component: &T,
    run: impl FnOnce(&T, isize) + 'static,
) {
    let weak = component.as_weak();
    // no event loop in the component tests: the window is never made there
    let spawned = slint::spawn_local(async move {
        let Some(component) = weak.upgrade() else {
            return;
        };
        let made = component.window().winit_window().await;
        match made.ok().and_then(|_| handle(component.window())) {
            Some(handle) => run(&component, handle),
            None => tracing::warn!("a capture window has no native handle"),
        }
    });
    if let Err(error) = spawned {
        tracing::debug!(%error, "a capture window was not set up");
    }
}

/// A window that is hidden when this goes. Dropping the handle of a shown window does not
/// hide it: Slint keeps the component alive, and on screen, until `hide()`.
pub(crate) struct OnScreen<T: ComponentHandle>(pub(crate) T);

impl<T: ComponentHandle> Deref for OnScreen<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

impl<T: ComponentHandle> Drop for OnScreen<T> {
    fn drop(&mut self) {
        // Hiding fails only without an event loop.
        let _ = self.0.hide();
    }
}
