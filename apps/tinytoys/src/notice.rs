//! The small window at the bottom right of the monitor with the cursor. It never takes focus.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, PhysicalPosition, Timer};
use tt_ui::{Theme, ToolWindow, apply_theme, create_tool_window};
use tt_win::window_style::{cursor_position, monitor_at, set_no_activate, set_tool_window};

use crate::ui::{NoticeWindow, Tokens, Tool};

const SHORT: Duration = Duration::from_secs(3);
/// A notice with a button stays longer, so that it can be reached.
const WITH_ACTION: Duration = Duration::from_secs(8);
/// Distance from the corner of the work area, in logical pixels.
const MARGIN: f32 = 12.0;

pub(crate) struct Text {
    pub(crate) text: String,
    pub(crate) action: Option<String>,
    pub(crate) tool: Tool,
}

struct Shown {
    window: NoticeWindow,
    number: u64,
}

/// One notice at a time; a new one replaces the old.
#[derive(Default)]
pub(crate) struct Notices {
    shown: Rc<RefCell<Option<Shown>>>,
    count: Cell<u64>,
}

impl Notices {
    pub(crate) fn show(
        &self,
        text: Text,
        theme: &Theme,
        on_action: impl Fn() + 'static,
    ) -> Result<(), slint::PlatformError> {
        self.close();
        create_tool_window(ToolWindow::Inactive, || self.create(text, theme, on_action))
    }

    pub(crate) fn close(&self) {
        if let Some(old) = self.shown.borrow_mut().take()
            && let Err(error) = old.window.hide()
        {
            tracing::warn!(%error, "notice not hidden");
        }
    }

    fn create(
        &self,
        text: Text,
        theme: &Theme,
        on_action: impl Fn() + 'static,
    ) -> Result<(), slint::PlatformError> {
        let window = NoticeWindow::new()?;
        apply_theme!(&window, theme);
        window.set_text(text.text.into());
        window.set_tool(text.tool);
        let lasts = if text.action.is_some() {
            WITH_ACTION
        } else {
            SHORT
        };
        window.set_action_text(text.action.unwrap_or_default().into());

        let number = self.count.get() + 1;
        self.count.set(number);
        let shown = self.shown.clone();
        window.on_action(move || {
            on_action();
            dismiss_later(&shown, number, Duration::ZERO);
        });
        place(&window);
        window.show()?;
        style_later(&window);
        *self.shown.borrow_mut() = Some(Shown { window, number });
        dismiss_later(&self.shown, number, lasts);
        Ok(())
    }
}

fn dismiss_later(shown: &Rc<RefCell<Option<Shown>>>, number: u64, after: Duration) {
    let shown = shown.clone();
    Timer::single_shot(after, move || {
        let current = shown.borrow().as_ref().map(|shown| shown.number);
        if current == Some(number)
            && let Some(old) = shown.borrow_mut().take()
            && let Err(error) = old.window.hide()
        {
            tracing::warn!(%error, "notice not hidden");
        }
    });
}

/// Bottom right of the work area, in physical pixels of the monitor with the cursor.
fn place(window: &NoticeWindow) {
    let monitor = cursor_position().and_then(monitor_at);
    match monitor {
        Ok(monitor) => {
            let scale = monitor.dpi as f32 / 96.0;
            let width = (window.get_view_width() + MARGIN) * scale;
            let height = (window.get_view_height() + MARGIN) * scale;
            let x = monitor.work.x + monitor.work.width - width.round() as i32;
            let y = monitor.work.y + monitor.work.height - height.round() as i32;
            window.window().set_position(PhysicalPosition::new(x, y));
        }
        Err(error) => tracing::warn!(%error, "no monitor for the notice"),
    }
}

fn style_later(window: &NoticeWindow) {
    crate::window::when_native(window.clone_strong(), |window, handle| {
        if let Err(error) = set_tool_window(handle).and_then(|()| set_no_activate(handle)) {
            tracing::warn!(%error, "notice not styled");
        }
        place(window);
    });
}
