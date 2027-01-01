//! The Quick Access popup in the app: what it asks of the shell, and what opens and closes it.

use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Instant;

use quick_access::{Host, QuickAccess, ToolAction, ToolState};
use tt_core::{AppHost as _, Appearance, ModuleId};
use tt_win::focus::Target;

use super::{App, PageOpener, later_on};
use crate::notice::Text;
use crate::pages::Page;
use crate::registry::ModuleState;
use crate::ui::Tool;

#[cfg(test)]
mod tests;

/// The popup calls this from its own callbacks, so whatever opens a window of ours waits for
/// a later turn of the event loop.
pub(super) struct PopupHost<P = Weak<App>> {
    pub(super) app: Weak<App>,
    pub(super) pages: P,
}

impl<P> PopupHost<P> {
    fn later(&self, run: impl FnOnce(&Rc<App>) + 'static) {
        if let Some(app) = self.app.upgrade() {
            later_on(&app, run);
        }
    }
}

impl App {
    fn save_quick_access_recent(self: &Rc<Self>, on: bool) {
        self.change(move |controller| {
            controller.edit(move |settings| settings.quick_access.recent_enabled = on);
        });
    }

    /// The settings page's `Recent` switch: turning it off deletes the saved history.
    pub(crate) fn set_quick_access_recent(self: &Rc<Self>, on: bool) {
        self.save_quick_access_recent(on);
        if let Some(popup) = self.quick_access.get() {
            popup.recent_changed(on);
        }
    }
}

impl<P: PageOpener> Host for PopupHost<P> {
    fn tool_state(&self, module: ModuleId) -> ToolState {
        let Some(app) = self.app.upgrade() else {
            return ToolState::Off;
        };
        // busy only while a module runs its own message loop; its tools are on then
        let Ok(controller) = app.controller.try_borrow() else {
            return ToolState::On;
        };
        if !controller.settings().is_enabled(module) {
            ToolState::Off
        } else if controller.registry.state(module) == ModuleState::Failed {
            ToolState::Failed
        } else {
            ToolState::On
        }
    }

    fn run_action(&self, action: ToolAction) {
        if let Some(app) = self.app.upgrade() {
            app.change(move |controller| {
                controller.run_action(action.module(), action.module_action());
            });
        }
    }

    fn open_tool_page(&self, module: ModuleId) {
        self.pages.open_page(Page::Tool(module));
    }

    fn open_settings(&self) {
        self.pages.open_page(Page::QuickAccess);
    }

    fn open_app_window(&self) {
        self.pages.open_page(Page::Overview);
    }

    fn recent_enabled(&self) -> bool {
        let app = self.app.upgrade();
        // busy only while a module runs its own message loop
        app.is_none_or(|app| {
            let controller = app.controller.try_borrow();
            controller.map_or(true, |c| c.settings().quick_access.recent_enabled)
        })
    }

    fn set_recent_enabled(&self, on: bool) {
        self.later(move |app| app.save_quick_access_recent(on));
    }

    fn show_tools(&self) -> bool {
        let app = self.app.upgrade();
        // busy only while a module runs its own message loop
        app.is_none_or(|app| {
            let controller = app.controller.try_borrow();
            controller.map_or(true, |c| c.settings().quick_access.show_tools)
        })
    }

    fn notice(&self, text: String) {
        self.later(move |app| {
            let text = Text {
                text,
                action: None,
                tool: Tool::App,
            };
            app.notice(text, || {});
        });
    }

    fn data_dir(&self) -> PathBuf {
        let app = self.app.upgrade();
        app.map(|app| app.data_folder().to_path_buf())
            .unwrap_or_default()
    }

    fn appearance(&self) -> Appearance {
        let app = self.app.upgrade();
        app.map_or_else(
            || crate::theme::current(Default::default()),
            |app| app.host.appearance(),
        )
    }
}

pub(super) fn wire(app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    let host = Rc::new(PopupHost {
        app: weak.clone(),
        pages: weak,
    });
    // set only here
    let _ = app.quick_access.set(QuickAccess::new(host));
    // the first layout is made now, so that the first opening is instant
    if app.quick_access_enabled() == Some(true) {
        later_on(app, |app| {
            if let Some(popup) = app.quick_access.get() {
                popup.prepare();
            }
        });
    } else if let Some(popup) = app.quick_access.get() {
        popup.set_enabled(false);
    }
}

impl App {
    fn quick_access_enabled(&self) -> Option<bool> {
        let controller = self.controller.try_borrow().ok()?;
        Some(controller.settings().quick_access.enabled)
    }

    /// Opens the popup and imports what Start has pinned and the layout lacks.
    pub(crate) fn import_into_quick_access(&self) {
        if let Some(popup) = self.quick_access.get() {
            if !popup.is_open() {
                self.popup_opening();
            }
            popup.open_and_import(Instant::now());
        }
    }

    /// After the layout file was put aside: makes a new one from Start.
    pub(crate) fn remake_quick_access_layout(&self) {
        if let Some(popup) = self.quick_access.get() {
            popup.prepare();
        }
    }

    /// Read before the popup takes the focus.
    fn popup_opening(&self) {
        let front = Target::foreground().map(|target| target.id());
        self.popup_origin.opening(front);
    }

    pub(super) fn toggle_quick_access(&self, at: Instant) {
        let Some(popup) = self.quick_access.get() else {
            return;
        };
        if !popup.is_open() {
            self.popup_opening();
        }
        popup.toggle(at);
    }

    /// Closes the popup for the switcher: the window it would return to, `None` when it was
    /// not open.
    pub(super) fn take_over_quick_access(&self) -> Option<isize> {
        let popup = self.quick_access.get()?;
        let open = popup.is_open();
        popup.close();
        self.popup_origin.taken(open)
    }

    pub(super) fn close_quick_access(&self) {
        if let Some(popup) = self.quick_access.get() {
            popup.close();
        }
    }

    /// After a change of the settings: keeps the warm popup alive only while Quick Access is on.
    pub(super) fn close_quick_access_when_off(&self) {
        if let Some(enabled) = self.quick_access_enabled()
            && let Some(popup) = self.quick_access.get()
        {
            popup.set_enabled(enabled);
        }
    }

    /// Re-warms pinned icons for newly connected monitor scales when displays change.
    pub(super) fn quick_access_display_changed(&self) {
        if let Some(popup) = self.quick_access.get() {
            popup.display_changed();
        }
    }
}
