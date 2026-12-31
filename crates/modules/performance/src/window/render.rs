//! Writes the state of the shown tab into the window.

use std::rc::Rc;

use slint::{ComponentHandle, Model, VecModel};
use tt_core::perf::{ProcessDetails, ProcessIdentity, Reading};
use tt_core::settings::PerformanceTab;

use super::performance::sync;
use super::{Inner, State, actions, details, flow};
use crate::list::{Row, RowId};
use crate::rules::Action;
use crate::ui::{DetailField, DetailsData, MenuItem, OverlayData, PerfWindow, ProcData};

/// The models of the panel and the menu. They live as long as the window and are changed in
/// place: a replaced model recreates the elements, losing the keyboard or a half done click.
#[derive(Default)]
pub(super) struct Models {
    fields: Rc<VecModel<DetailField>>,
    menu: Rc<VecModel<MenuItem>>,
}

impl Models {
    pub(super) fn connect(&self, ui: &PerfWindow) {
        ui.global::<DetailsData<'_>>()
            .set_fields(self.fields.clone().into());
        ui.global::<OverlayData<'_>>()
            .set_menu_items(self.menu.clone().into());
    }
}

/// Like `sync`, but a submenu keeps its model too.
fn sync_menu(model: &VecModel<MenuItem>, mut items: Vec<MenuItem>) {
    for (at, item) in items.iter_mut().enumerate() {
        let Some(old) = model.row_data(at) else {
            continue;
        };
        let kept = old.children.as_any().downcast_ref::<VecModel<_>>();
        if let Some(kept) = kept.filter(|_| item.children.row_count() > 0) {
            sync(kept, item.children.iter().collect());
            item.children = old.children.clone();
        }
    }
    sync(model, items);
}

impl Inner {
    /// Shows the state of the shown tab.
    pub(super) fn render(&self) {
        let tab = self.state.borrow().view.tab;
        match tab {
            PerformanceTab::Processes => self.render_processes(),
            PerformanceTab::Performance => {
                self.state.borrow().perf.render(&self.ui);
                self.render_history();
            }
            PerformanceTab::System => self.render_system(),
            PerformanceTab::Connections => self.render_connections(),
        }
        self.render_files();
    }

    pub(super) fn render_processes(&self) {
        let wanted = {
            let mut state = self.state.borrow_mut();
            let state = &mut *state;
            state.procs.hold.menu_or_dialog_open = state.flow.open();
            state.procs.hold.frozen = state.freeze.frozen();
            state.procs.rebuild(std::time::Instant::now());
            // the process of the panel exited
            if state.procs.chosen.selection().is_none() {
                state.details_open = false;
            }
            let paused = state.view.paused;
            let data = self.ui.global::<ProcData<'_>>();
            state.procs.show(&data, paused);
            let sort = state.procs.chosen.sort();
            data.set_sort_column(sort.key as i32);
            data.set_sort_descending(sort.descending);
            data.set_scope(state.procs.chosen.filter().scope as i32);
            state.procs.wanted_icons()
        };
        let size = (16.0 * self.ui.window().scale_factor()).round() as u32;
        for path in wanted {
            self.services.engine.read_icon(path, size);
        }
        self.render_actions();
    }

    /// The End task button, the details panel and an open menu.
    pub(super) fn render_actions(&self) {
        let state = self.state.borrow();
        let data = self.ui.global::<ProcData<'_>>();
        let selected = state.procs.selected_row();
        let (can_end, hint) = selected.map_or((false, String::new()), |row| {
            actions::reason(
                state
                    .protection
                    .check(&state.procs, &row.id, Action::EndTask),
            )
        });
        data.set_can_end(can_end);
        data.set_end_hint(hint.into());
        let menu_row = match &state.flow.overlay {
            flow::Overlay::Menu(row) => Some(row),
            _ => None,
        };
        let notice = menu_row.map(|row| {
            actions::reason(state.protection.check(&state.procs, row, Action::EndTask)).1
        });
        self.ui
            .global::<OverlayData<'_>>()
            .set_menu_notice(notice.unwrap_or_default().into());
        let panel = self.ui.global::<DetailsData<'_>>();
        // the file users panel takes the place of the details
        let details = state.details_open && state.files.is_none();
        panel.set_open(details && selected.is_some());
        if let Some(row) = selected.filter(|_| details) {
            self.fill_details(&state, &panel, row);
        }
        if let flow::Overlay::Menu(row) = &state.flow.overlay {
            let items = actions::menu(
                &state.protection,
                &state.procs,
                row,
                details_of(&state.details, row),
            );
            sync_menu(&self.models.menu, items);
        }
    }

    pub(super) fn fill_details(&self, state: &State, panel: &DetailsData<'_>, row: &Row) {
        let read = details_of(&state.details, &row.id);
        let (title, fields) = details::fields(&state.procs, row, read);
        panel.set_title(title.into());
        sync(&self.models.fields, fields);
        let check = |action| actions::reason(state.protection.check(&state.procs, &row.id, action));
        let (end, end_hint) = check(Action::EndTask);
        let (tree, tree_hint) = check(Action::EndTree);
        let (open, open_hint) = check(Action::OpenFileLocation);
        panel.set_can_end(end);
        panel.set_end_hint(end_hint.clone().into());
        panel.set_can_tree(tree);
        panel.set_tree_hint(tree_hint.into());
        panel.set_can_open(open);
        panel.set_open_hint(open_hint.into());
        panel.set_note(end_hint.into());
    }
}

/// The details read for the process of `row`.
pub(super) fn details_of<'a>(
    read: &'a Option<(ProcessIdentity, Reading<ProcessDetails>)>,
    row: &RowId,
) -> Option<&'a Reading<ProcessDetails>> {
    match (read, row) {
        (Some((identity, details)), RowId::Process(wanted)) if identity == wanted => Some(details),
        _ => None,
    }
}
