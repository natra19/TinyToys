//! Lets a crate say what the window it is about to create is, without knowing the app.
//!
//! The app's window-attributes hook reads it while the native window is set up (during the
//! component's `new`), so that a tool window never gets a taskbar button, not even for a frame.

use std::cell::Cell;

/// A window without a taskbar button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolWindow {
    /// May take the keyboard, like a popup.
    Active,
    /// Is not activated when shown, like a notice.
    Inactive,
}

thread_local! {
    static CREATING: Cell<Option<ToolWindow>> = const { Cell::new(None) };
}

/// Runs `create`; a window it makes is a tool window of this kind.
pub fn create_tool_window<T>(kind: ToolWindow, create: impl FnOnce() -> T) -> T {
    let _restore = Restore(CREATING.replace(Some(kind)));
    create()
}

/// What the window being created right now is; `None` for an ordinary window.
pub fn creating_tool_window() -> Option<ToolWindow> {
    CREATING.get()
}

/// Puts the outer value back, also when `create` panics.
struct Restore(Option<ToolWindow>);

impl Drop for Restore {
    fn drop(&mut self) {
        CREATING.set(self.0);
    }
}

#[cfg(test)]
mod tests;
