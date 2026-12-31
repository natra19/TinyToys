//! The System info tab: its load state, the chosen page and what its controls do. The data
//! lives here, so it goes with the window.

mod view;

#[cfg(test)]
mod tests;

use std::rc::Rc;

use slint::{ComponentHandle, VecModel};
use tt_core::perf::system::{Section, SectionId, SystemError};
use tt_core::settings::PerformanceTab;

use super::Inner;
use super::performance::sync;
use crate::rules::CLIPBOARD_BUSY;
use crate::system::report;
use crate::system::state::{LoadRequest, SystemState};
use crate::system::view::is_hidden;
use crate::ui::{PerfWindow, RailKey, SysData, SysEntry, SysTile};

#[derive(Default)]
pub(super) struct System {
    pub(super) state: SystemState,
    /// The page shown; `None` is the overview. Kept while the window is open.
    page: Option<SectionId>,
    /// Copies asked for and not answered yet.
    copies: u32,
    models: Models,
}

/// Live as long as the window and are changed in place: a replaced model recreates the
/// elements, losing the keyboard or a half done click.
#[derive(Default)]
struct Models {
    entries: Rc<VecModel<SysEntry>>,
    tiles: Rc<VecModel<SysTile>>,
    blocks: view::Blocks,
}

impl System {
    pub(super) fn connect(&self, ui: &PerfWindow) {
        let data = ui.global::<SysData<'_>>();
        data.set_entries(self.models.entries.clone().into());
        data.set_tiles(self.models.tiles.clone().into());
        data.set_blocks(self.models.blocks.model());
        data.set_vendor_note(crate::system::view::VENDOR_DISK.into());
    }

    fn render(&mut self, ui: &PerfWindow) {
        if self.page.is_some_and(|id| self.hidden(id)) {
            self.page = None;
        }
        sync(&self.models.entries, view::entries(&self.state));
        view::page(&self.state, self.page, &self.models, ui);
    }

    fn hidden(&self, id: SectionId) -> bool {
        self.state.get(id).data().is_some_and(is_hidden)
    }

    /// The page a list key moves to.
    fn step(&self, key: RailKey) -> Option<SectionId> {
        let shown: Vec<Option<SectionId>> = std::iter::once(None)
            .chain(
                SectionId::ALL
                    .into_iter()
                    .filter(|&id| !self.hidden(id))
                    .map(Some),
            )
            .collect();
        let at = shown
            .iter()
            .position(|&page| page == self.page)
            .unwrap_or(0);
        let next = match key {
            RailKey::Up => at.saturating_sub(1),
            RailKey::Down => (at + 1).min(shown.len() - 1),
            RailKey::Home => 0,
            RailKey::End => shown.len() - 1,
        };
        shown[next]
    }
}

/// The section of a page number; 0 is the overview.
fn section_of(page: i32) -> Option<SectionId> {
    let index = usize::try_from(page).ok()?.checked_sub(1)?;
    SectionId::ALL.get(index).copied()
}

impl Inner {
    pub(super) fn render_system(&self) {
        self.state.borrow_mut().system.render(&self.ui);
    }

    fn load(&self, request: Option<LoadRequest>) {
        if let Some(request) = request {
            self.services
                .engine
                .load_sections(request.generation, request.sections);
        }
    }

    /// The tab is shown: the first time loads everything.
    pub(super) fn system_opened(&self) {
        let request = self.state.borrow_mut().system.state.opened();
        self.load(request);
        self.render_system();
    }

    pub(super) fn system_refresh(&self) {
        let request = self.state.borrow_mut().system.state.refresh();
        self.load(Some(request));
        self.render_system();
        // a focused Retry goes with the failure it was for
        self.keep_keyboard();
    }

    /// Storage that was already read is read again, under the new permission.
    pub(super) fn vendor_disks_changed(&self, on: bool) {
        self.services.engine.allow_vendor_disks(on);
        let request = self
            .state
            .borrow_mut()
            .system
            .state
            .reload(SectionId::Storage);
        self.load(request);
        self.render_system();
    }

    fn system_retry(&self) {
        let request = {
            let mut state = self.state.borrow_mut();
            let page = state.system.page;
            page.and_then(|id| state.system.state.retry(id))
        };
        if request.is_some() {
            // the button goes: the keyboard stays on the tab
            self.focus_system();
        }
        self.load(request);
        self.render_system();
    }

    /// Puts the keyboard into the page list.
    pub(super) fn focus_system(&self) {
        let data = self.ui.global::<SysData<'_>>();
        data.set_list_serial(data.get_list_serial() + 1);
    }

    pub(super) fn section_read(
        &self,
        generation: u64,
        id: SectionId,
        result: Result<Section, SystemError>,
    ) {
        let (changed, tab) = {
            let mut state = self.state.borrow_mut();
            let changed = state.system.state.receive(generation, id, result);
            (changed, state.view.tab)
        };
        if changed && tab == PerformanceTab::System {
            self.render_system();
        }
    }

    /// `all`: every section; else the page shown.
    pub(super) fn system_copy(&self, all: bool) {
        let text = {
            let mut state = self.state.borrow_mut();
            let system = &mut state.system;
            let text = match (all, system.page) {
                (true, _) => Some(report::all(&system.state)),
                (false, None) => Some(report::overview(&system.state)),
                (false, Some(id)) => report::section(&system.state, id),
            };
            if text.is_some() {
                system.copies += 1;
            }
            text
        };
        if let Some(text) = text {
            self.services.engine.copy(text);
        }
    }

    pub(super) fn copied(&self, done: bool) {
        let ours = {
            let mut state = self.state.borrow_mut();
            let ours = state.system.copies > 0;
            state.system.copies = state.system.copies.saturating_sub(1);
            ours
        };
        let said = if ours { report::COPIED } else { "Copied" };
        self.toast(if done { said } else { CLIPBOARD_BUSY });
    }

    fn show_page(&self, page: Option<SectionId>) {
        self.state.borrow_mut().system.page = page;
        self.render_system();
    }

    /// The tile goes with the overview: the keyboard goes to the page it opened.
    fn tile_chosen(&self, page: i32) {
        self.show_page(section_of(page));
        let data = self.ui.global::<SysData<'_>>();
        data.set_page_serial(data.get_page_serial() + 1);
    }

    fn page_key(&self, key: RailKey) {
        let next = self.state.borrow().system.step(key);
        self.show_page(next);
    }

    fn confirming(&self, on: bool) {
        self.ui.global::<SysData<'_>>().set_confirming(on);
    }

    /// The question was answered with yes: the setting of the settings page.
    fn turn_on_vendor_disks(&self) {
        self.confirming(false);
        self.state.borrow_mut().view.vendor_disks = true;
        self.remember(|stored| stored.vendor_disk_queries = true);
        self.vendor_disks_changed(true);
        self.focus_system();
    }

    pub(super) fn wire_system(&self) {
        let data = self.ui.global::<SysData<'_>>();
        let me = self.me.clone();
        data.on_refresh_clicked(move || Self::guarded(&me, |i| i.system_refresh()));
        let me = self.me.clone();
        data.on_copy_all_clicked(move || Self::guarded(&me, |i| i.system_copy(true)));
        let me = self.me.clone();
        data.on_copy_clicked(move || Self::guarded(&me, |i| i.system_copy(false)));
        let me = self.me.clone();
        data.on_retry_clicked(move || Self::guarded(&me, |i| i.system_retry()));
        let me = self.me.clone();
        data.on_device_manager_clicked(move || {
            Self::guarded(&me, |i| i.services.engine.open_device_manager());
        });
        let me = self.me.clone();
        data.on_page_chosen(move |page| {
            Self::guarded(&me, |i| i.show_page(section_of(page)));
        });
        let me = self.me.clone();
        data.on_tile_chosen(move |page| Self::guarded(&me, |i| i.tile_chosen(page)));
        let me = self.me.clone();
        data.on_list_key(move |key| Self::guarded(&me, |i| i.page_key(key)));
        let me = self.me.clone();
        data.on_turn_on_clicked(move || Self::guarded(&me, |i| i.confirming(true)));
        let me = self.me.clone();
        data.on_turn_on_cancelled(move || {
            Self::guarded(&me, |i| {
                i.confirming(false);
                i.focus_system();
            });
        });
        let me = self.me.clone();
        data.on_turn_on_confirmed(move || Self::guarded(&me, |i| i.turn_on_vendor_disks()));
    }
}
