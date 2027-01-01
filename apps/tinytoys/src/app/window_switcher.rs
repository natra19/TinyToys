//! The window switcher in the app: what it asks of the shell, and what drives it.

use std::cell::Cell;
use std::rc::{Rc, Weak};

use tt_core::{AppHost as _, Appearance};
use window_switcher::{Host, Open, Switcher};

use super::{App, PageOpener, later_on};
use crate::notice::Text;
use crate::pages::Page;
use crate::shell::{Press, ShellPress};
use crate::ui::Tool;

#[cfg(test)]
mod tests;

/// The window the open popup would return to. The popup itself is in front by then, so the
/// switcher cannot read it from the desktop.
#[derive(Default)]
pub(super) struct PopupOrigin(Cell<Option<isize>>);

impl PopupOrigin {
    /// The popup is about to open over `front`.
    pub(super) fn opening(&self, front: Option<isize>) {
        self.0.set(front);
    }

    /// The popup was closed for the switcher; `was_open` says whether it was there at all.
    pub(super) fn taken(&self, was_open: bool) -> Option<isize> {
        let origin = self.0.take();
        was_open.then_some(origin).flatten()
    }
}

pub(super) struct SwitcherHost<P = Weak<App>> {
    pub(super) app: Weak<App>,
    pub(super) pages: P,
}

impl<P: PageOpener> Host for SwitcherHost<P> {
    fn appearance(&self) -> Appearance {
        let app = self.app.upgrade();
        app.map_or_else(
            || crate::theme::current(Default::default()),
            |app| app.host.appearance(),
        )
    }

    fn layout(&self) -> window_switcher::SwitcherLayout {
        self.app
            .upgrade()
            .and_then(|app| {
                app.controller
                    .try_borrow()
                    .ok()
                    .map(|c| c.settings().window_switcher.layout)
            })
            .unwrap_or_default()
    }

    fn show_tabs(&self) -> bool {
        self.app
            .upgrade()
            .and_then(|app| {
                app.controller
                    .try_borrow()
                    .ok()
                    .map(|c| c.settings().window_switcher.show_tabs)
            })
            .unwrap_or(true)
    }

    fn notice(&self, text: &str) {
        let Some(app) = self.app.upgrade() else {
            return;
        };
        let text = Text {
            text: text.to_owned(),
            action: None,
            tool: Tool::App,
        };
        // the switcher calls from its own callbacks
        later_on(&app, move |app| app.notice(text, || {}));
    }

    /// The popup is hidden before the windows are read, so nothing has to be left out.
    fn excluded_windows(&self) -> Vec<isize> {
        Vec::new()
    }

    fn close_quick_access(&self) -> Option<isize> {
        self.app.upgrade()?.take_over_quick_access()
    }

    fn open_settings(&self) {
        self.pages.open_page(Page::QuickSwitch);
    }
}

pub(super) fn wire(app: &Rc<App>) {
    let weak = Rc::downgrade(app);
    let host = Rc::new(SwitcherHost {
        app: weak.clone(),
        pages: weak,
    });
    // set only here
    let _ = app.switcher.set(Switcher::new(host));
}

fn open_of(press: Press) -> Open {
    match press {
        Press::Forward => Open::Forward,
        Press::Back => Open::Backward,
        Press::Pin => Open::Pinned,
    }
}

impl App {
    /// Opens Quick Switch in search mode (stays open without holding a modifier key).
    pub(crate) fn open_switcher(&self) {
        let Some(switcher) = self.switcher.get() else {
            return;
        };
        let chord = self.controller.try_borrow().ok().and_then(|c| {
            c.settings()
                .window_switcher
                .enabled
                .then(|| {
                    c.registered(crate::shell::ShellAction::WindowSwitcher.id())
                        .or(c.settings().window_switcher.open_hotkey)
                        .or_else(|| tt_core::Settings::default().window_switcher.open_hotkey)
                })
                .flatten()
        });
        if let Some(chord) = chord {
            switcher.press(Open::Pinned, chord, std::time::Instant::now());
        }
    }

    pub(super) fn press_switcher(&self, press: ShellPress) {
        if let Some(switcher) = self.switcher.get() {
            switcher.press(open_of(press.press), press.chord, press.at);
        }
    }

    /// Closes it and gives the focus back to the window that was in front.
    pub(super) fn cancel_switcher(&self) {
        if let Some(switcher) = self.switcher.get() {
            switcher.cancel();
        }
    }

    /// Closes it and leaves the focus where it is.
    pub(super) fn close_switcher(&self) {
        if let Some(switcher) = self.switcher.get() {
            switcher.close();
        }
    }

    /// After a change of the settings or of Windows: turned off, or another theme.
    pub(super) fn update_switcher(&self) {
        let Some(switcher) = self.switcher.get() else {
            return;
        };
        let enabled = self
            .controller
            .try_borrow()
            .map(|controller| controller.settings().window_switcher.enabled);
        if enabled.is_ok_and(|enabled| !enabled) {
            switcher.close();
        }
        switcher.appearance_changed();
    }
}
