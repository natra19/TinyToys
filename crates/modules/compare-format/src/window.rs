//! The Compare & Format window: tabs, keys, what comes back from other threads. Format is in
//! `format`, Compare in `compare`. Everything outside the window is behind [`Desktop`].
//! Content, file names and paths are never stored or logged.

mod compare;
mod compute;
mod desktop;
#[cfg(test)]
pub(crate) mod fake;
mod files;
mod format;
mod pane;
mod shell;
mod tree;
mod wiring;

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod tests;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use slint::ComponentHandle;
use tt_core::Appearance;
use tt_core::settings::{CompareFormat, CompareTab};
use tt_ui::{apply_theme, release_modifiers};

use self::compare::Compare;
use self::files::Waiting;
use self::format::FormatTab;
use self::pane::{Pane, PaneId};
pub(crate) use desktop::{Clip, Desktop, Job, Reply, Reporter, SaveTo, TimerKind};
pub(crate) use files::SAVE_FAILED;
pub(crate) use shell::Services;
use shell::Shell;

use crate::ui::{Command, CompareData, CompareWindow, Tokens};

const TABS: [CompareTab; 2] = [CompareTab::Format, CompareTab::Compare];

/// The open window. Dropping it closes and destroys it, with all content.
pub(crate) struct OpenWindow {
    inner: Rc<Inner>,
    /// The size asked for when it opened.
    wanted: (u16, u16),
}

/// The side to remember of a closing window: a size the screen forced on it
/// does not replace the one asked for.
fn kept(now: u16, placed: Option<u16>, wanted: u16) -> u16 {
    match placed {
        Some(placed) if placed < wanted && now.abs_diff(placed) <= 1 => wanted,
        _ => now,
    }
}

struct Inner {
    me: std::rc::Weak<Inner>,
    ui: CompareWindow,
    shell: Rc<Shell>,
    format: Rc<FormatTab>,
    compare: Rc<Compare>,
    /// Tells the replies for this window from those for one closed before.
    serial: u64,
    /// The requests for dialogs and the clipboard that were not answered.
    waiting: RefCell<Waiting>,
    closed: Cell<bool>,
}

impl OpenWindow {
    pub(crate) fn open(
        services: Services,
        stored: &CompareFormat,
        appearance: &Appearance,
        serial: u64,
    ) -> Result<Self, slint::PlatformError> {
        let ui = CompareWindow::new()?;
        apply_theme!(&ui, appearance);
        let shell = Shell::new(services, &ui);
        let inner = Rc::new_cyclic(|me| Inner {
            me: me.clone(),
            format: FormatTab::new(&shell, &ui, stored),
            compare: Compare::new(&shell, &ui, stored),
            serial,
            waiting: RefCell::default(),
            closed: Cell::new(false),
            shell,
            ui,
        });
        inner.wire();
        let tab = TABS.iter().position(|&tab| tab == stored.tab).unwrap_or(0);
        inner.ui.set_tab(tab as i32);
        inner.ui.show()?;
        let size = (stored.window_width, stored.window_height);
        inner
            .shell
            .desktop()
            .present(&inner.ui, size, appearance.dark);
        inner.enter_tab();
        Ok(Self {
            inner,
            wanted: size,
        })
    }

    pub(crate) fn bring_forward(&self) {
        let window = self.inner.ui.window();
        window.set_minimized(false);
        self.inner.shell.desktop().activate(window);
    }

    pub(crate) fn set_appearance(&self, appearance: &Appearance) {
        apply_theme!(&self.inner.ui, appearance);
        self.inner
            .shell
            .desktop()
            .retheme(&self.inner.ui, appearance.dark);
    }

    pub(crate) fn settings_changed(&self, stored: &CompareFormat) {
        self.inner.format.settings_changed(stored);
        self.inner.compare.settings_changed(stored);
    }

    pub(crate) fn reply(&self, reply: Reply) {
        self.inner.reply(reply);
    }

    /// The size to remember, in logical pixels; `None` while maximized or minimized.
    pub(crate) fn size(&self) -> Option<(u16, u16)> {
        let window = self.inner.ui.window();
        if window.is_maximized() || window.is_minimized() {
            return None;
        }
        let size = window.size().to_logical(window.scale_factor());
        let side = |value: f32, least: u16| (value.round() as u16).max(least);
        let width = side(size.width, *CompareFormat::WINDOW_WIDTH.start());
        let height = side(size.height, *CompareFormat::WINDOW_HEIGHT.start());
        let placed = self.inner.shell.desktop().placed();
        Some((
            kept(width, placed.map(|p| p.0), self.wanted.0),
            kept(height, placed.map(|p| p.1), self.wanted.1),
        ))
    }

    #[cfg(test)]
    pub(crate) fn ui(&self) -> &CompareWindow {
        &self.inner.ui
    }
}

impl Drop for OpenWindow {
    fn drop(&mut self) {
        let inner = &self.inner;
        inner.closed.set(true);
        let desktop = inner.shell.desktop();
        desktop.close_dialogs();
        desktop.disarm(TimerKind::Validate);
        inner.shell.jobs.cancel_all();
        desktop.disarm(TimerKind::Working);
        let had_keyboard = desktop.has_keyboard(inner.ui.window());
        release_modifiers(inner.ui.window());
        if let Err(error) = inner.ui.hide() {
            tracing::warn!(%error, "Compare & Format not hidden");
        }
        inner.format.release();
        inner.compare.release();
        // releasing asks for nothing that may run later
        inner.shell.jobs.cancel_all();
        // closed by a focus change: the keyboard stays where the user put it
        if had_keyboard {
            desktop.return_focus();
        }
    }
}

impl Inner {
    fn tab(&self) -> CompareTab {
        let index = usize::try_from(self.ui.get_tab()).unwrap_or(0);
        TABS.get(index).copied().unwrap_or_default()
    }

    fn set_tab(&self, tab: i32) {
        let Some(&wanted) = usize::try_from(tab).ok().and_then(|i| TABS.get(i)) else {
            return;
        };
        if wanted == self.tab() {
            return;
        }
        // arrows on the tab strip leave the keyboard there
        let on_strip = self.ui.get_tabs_focused();
        if !on_strip {
            self.ui.invoke_hold_keyboard();
        }
        if self.tab() == CompareTab::Compare {
            self.compare.hidden();
        }
        self.ui
            .global::<CompareData<'_>>()
            .set_stage_tabs_focused(false);
        self.ui.global::<CompareData<'_>>().set_menu_open(false);
        self.ui.set_tab(tab);
        self.shell.remember(move |s| s.tab = wanted);
        if !on_strip {
            self.enter_tab();
        }
    }

    /// Puts the keyboard into the shown tab.
    fn enter_tab(&self) {
        self.ui.invoke_hold_keyboard();
        match self.tab() {
            CompareTab::Format => self.format.pane.focus(),
            CompareTab::Compare => self.compare.shown(),
        }
    }

    fn command(&self, command: Command) -> bool {
        match command {
            Command::Close => {
                self.close_later();
                true
            }
            Command::OtherTab => {
                self.set_tab((self.ui.get_tab() + 1) % TABS.len() as i32);
                true
            }
            Command::Open if self.tab() == CompareTab::Compare => {
                self.open_file(self.compare.focused_pane());
                true
            }
            Command::Paste if self.tab() == CompareTab::Compare && !self.compare.in_result() => {
                self.paste(self.compare.focused_pane());
                true
            }
            _ if self.tab() == CompareTab::Compare => self.compare.command(command),
            Command::Cancel => self.format.cancel() || self.format.clear_search(),
            Command::Escape => self.format.pane.drop_selection(),
            Command::Open => {
                self.open_file(PaneId::Input);
                true
            }
            Command::Paste => {
                self.paste(PaneId::Input);
                true
            }
            Command::Save => {
                self.save_as();
                true
            }
            Command::CopyResult => self.format.copy_result(),
            Command::GoToError => self.format.go_to_error(),
            Command::Search => self.format.focus_search(),
            Command::CopyPath => self.format.copy_path(),
            Command::CopyValue => self.format.copy_value(),
            Command::Compare | Command::NextChange | Command::PreviousChange => false,
        }
    }

    fn pane(&self, id: PaneId) -> Option<Rc<Pane>> {
        match id {
            PaneId::Input => Some(self.format.pane.clone()),
            PaneId::Left | PaneId::Right => self.compare.pane(id),
        }
    }

    /// Text was pasted or opened into a pane.
    fn replaced(&self, id: PaneId) {
        match id {
            PaneId::Input => self.format.run(),
            PaneId::Left | PaneId::Right => self.compare.changed(id),
        }
    }

    fn close_later(&self) {
        let close = self.shell.services.close.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || close());
    }
}
