//! The context menu and the actions of the menu and the details panel.

use slint::ComponentHandle;

use super::actions::PRIORITIES;
use super::details::{COPY_COMMAND, COPY_PATH};
use super::flow::{self, Overlay};
use super::{Inner, details_of};
use crate::list::RowId;
use crate::rules::Action;
use crate::ui::OverlayData;

impl Inner {
    pub(super) fn open_menu(&self, index: i32, x: f32, y: f32) {
        let Some(row) = self.row_at(index) else {
            return;
        };
        self.abandon_overlay();
        self.select_row(index);
        if let RowId::Process(identity) = row {
            self.services.engine.read_details(identity);
        }
        {
            let mut state = self.state.borrow_mut();
            state.menu_row = Some(row.clone());
            state.flow.overlay = Overlay::Menu(row);
        }
        self.render();
        let data = self.ui.global::<OverlayData<'_>>();
        data.set_menu_x(x);
        data.set_menu_y(y);
        data.set_menu_open(true);
    }

    pub(super) fn menu_closed(&self) {
        {
            let mut state = self.state.borrow_mut();
            if matches!(state.flow.overlay, Overlay::Menu(_)) {
                state.flow.overlay = Overlay::None;
            }
        }
        flow::hide(&self.ui.global::<OverlayData<'_>>());
        self.focus_list();
    }

    /// Closes the menu of a process that exited and says so.
    pub(super) fn drop_gone_menu(&self) {
        let gone = {
            let state = self.state.borrow();
            matches!(&state.flow.overlay, Overlay::Menu(row)
                if state.procs.records_of(row).is_empty())
        };
        if gone {
            self.abandon_overlay();
            self.ui.invoke_hold_keyboard();
            self.focus_list();
            self.gone();
        }
    }

    pub(super) fn menu_picked(&self, id: &str) {
        let Some(row) = self.state.borrow().menu_row.clone() else {
            return;
        };
        match id {
            "end" => self.end_row(&row, false),
            "tree" => self.end_row(&row, true),
            "open" => self.open_location(&row),
            "copy" => self.copy_row(),
            "copy-path" => self.copy_path(&row),
            "copy-command" => self.copy_command(&row),
            "details" => self.open_details(),
            "eco" => self.toggle_efficiency(&row),
            _ => self.set_priority(&row, id),
        }
    }

    /// Whether `action` may still be done to the row, which may have changed since shown.
    pub(super) fn may(&self, row: &RowId, action: Action) -> bool {
        let state = self.state.borrow();
        state.protection.check(&state.procs, row, action).is_ok()
    }

    pub(super) fn set_priority(&self, row: &RowId, id: &str) {
        let priority = PRIORITIES.iter().find(|(item, _, _)| *item == id);
        if let (RowId::Process(identity), Some(&(_, _, priority))) = (row, priority)
            && self.may(row, Action::SetPriority)
        {
            self.services.engine.set_priority(*identity, priority);
        }
    }

    pub(super) fn toggle_efficiency(&self, row: &RowId) {
        let on = {
            let state = self.state.borrow();
            details_of(&state.details, row)
                .and_then(|d| d.as_ref().ok())
                .and_then(|d| d.efficiency_mode.ok())
        };
        if let (RowId::Process(identity), Some(on)) = (row, on)
            && self.may(row, Action::EfficiencyMode)
        {
            self.services.engine.set_efficiency(*identity, !on);
        }
    }

    pub(super) fn path_of(&self, row: &RowId) -> Option<std::path::PathBuf> {
        let state = self.state.borrow();
        let records = state.procs.records_of(row);
        records
            .iter()
            .find_map(|(_, facts)| facts.and_then(|f| f.path.clone().ok()))
    }

    pub(super) fn open_location(&self, row: &RowId) {
        if let Some(path) = self.path_of(row) {
            self.services.engine.open_file_location(path);
        }
    }

    pub(super) fn copy_path(&self, row: &RowId) {
        if let Some(path) = self.path_of(row) {
            self.services
                .engine
                .copy(path.to_string_lossy().into_owned());
        }
    }

    pub(super) fn copy_command(&self, row: &RowId) {
        let RowId::Process(identity) = row else {
            return;
        };
        let read = {
            let state = self.state.borrow();
            details_of(&state.details, row).map(|d| d.as_ref().map(|d| d.command_line.clone()).ok())
        };
        match read.flatten() {
            Some(Ok(line)) => self.services.engine.copy(line),
            Some(Err(why)) => self.toast(&why.message()),
            None => {
                self.state.borrow_mut().copy_command = Some(*identity);
                self.services.engine.read_details(*identity);
            }
        }
    }

    pub(super) fn details_copy(&self, id: &str) {
        let Some(row) = self.selected_id() else {
            return;
        };
        match id {
            COPY_PATH => self.copy_path(&row),
            COPY_COMMAND => self.copy_command(&row),
            _ => {}
        }
    }

    pub(super) fn selected_id(&self) -> Option<RowId> {
        let state = self.state.borrow();
        state.procs.selected_row().map(|r| r.id.clone())
    }

    pub(super) fn details_more(&self, x: f32, y: f32) {
        if let Some(at) = self.selected_index() {
            self.open_menu(at, x, y);
        }
    }
}
