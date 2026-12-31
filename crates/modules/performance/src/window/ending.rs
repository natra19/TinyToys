//! Ending processes: the request, the dialog for its answer, the result.

use slint::ComponentHandle;
use tt_core::perf::ProcessIdentity;

use super::Inner;
use super::flow::{self, Asked, EndKind, Overlay};
use crate::engine::{Blocked, EndRequest, EndScope};
use crate::format::{Target, end_dialog, end_tree_dialog, row_name};
use crate::list::RowId;
use crate::rules::{Action, PROCESS_GONE, Refusal, end_result};
use crate::ui::OverlayData;

impl Inner {
    /// Del, Shift+Del or a button, on the selected row.
    pub(super) fn end_requested(&self, tree: bool) {
        if let Some(row) = self.selected_id() {
            self.end_row(&row, tree);
        }
    }

    pub(super) fn end_row(&self, row: &RowId, tree: bool) {
        let action = if tree {
            Action::EndTree
        } else {
            Action::EndTask
        };
        let found = {
            let state = self.state.borrow();
            let shown = state.procs.view.rows.iter().find(|r| r.id == *row);
            shown.map(|shown| {
                let check = state.protection.check(&state.procs, row, action);
                let members = state.procs.members_of(row);
                let name = match row {
                    RowId::Group(_) => row_name(shown),
                    RowId::Process(_) => shown.name.clone(),
                };
                (check, members, name)
            })
        };
        let Some((check, members, name)) = found else {
            if self.state.borrow().procs.records_of(row).is_empty() {
                self.gone();
            }
            return;
        };
        self.abandon_overlay();
        if let Err(refusal) = check {
            self.refuse(&name, refusal);
            return;
        }
        let mut members: Vec<ProcessIdentity> = members.into_iter().collect();
        members.sort();
        let (kind, scope) = match row {
            RowId::Process(identity) if tree => (EndKind::Tree, EndScope::Tree(*identity)),
            RowId::Process(_) => (EndKind::Task, EndScope::Tasks(members)),
            RowId::Group(_) => (EndKind::Group, EndScope::Tasks(members)),
        };
        self.prepare(kind, name, scope);
    }

    /// End task on one process that need not be a shown row.
    pub(super) fn ask_to_end_one(&self, identity: ProcessIdentity, name: String) {
        let scope = EndScope::Tasks(vec![identity]);
        self.prepare(EndKind::Task, name, scope);
    }

    /// Asks the engine; the dialog comes with its answer.
    fn prepare(&self, kind: EndKind, name: String, scope: EndScope) {
        let asked = Asked {
            request: flow::next_request(),
            kind,
            name,
        };
        let request = asked.request;
        self.state.borrow_mut().flow.pending = Some(asked);
        self.services.engine.prepare_end(request, scope);
    }

    pub(super) fn refuse(&self, name: &str, refusal: Refusal) {
        let data = self.ui.global::<OverlayData<'_>>();
        let overlay = flow::show_refused(&data, name, refusal);
        self.state.borrow_mut().flow.overlay = overlay;
    }

    pub(super) fn end_ready(&self, request: EndRequest, targets: Vec<(ProcessIdentity, String)>) {
        let asked = {
            let mut state = self.state.borrow_mut();
            // an answer for an older request is ignored
            if state
                .flow
                .pending
                .as_ref()
                .is_none_or(|a| a.request != request)
            {
                return;
            }
            state.flow.answered(request)
        };
        let Some(asked) = asked else {
            return;
        };
        if targets.is_empty() {
            self.services.engine.cancel_end(request);
            self.gone();
            return;
        }
        let images: Vec<String> = {
            let state = self.state.borrow();
            targets
                .iter()
                .map(|(identity, _)| {
                    let names = state.procs.names_of(*identity);
                    names.map_or_else(String::new, |n| n.1)
                })
                .collect()
        };
        let listed: Vec<Target<'_>> = targets
            .iter()
            .zip(&images)
            .map(|((identity, name), image)| Target {
                name,
                image,
                pid: identity.pid,
            })
            .collect();
        let dialog = match asked.kind {
            EndKind::Tree => end_tree_dialog(&listed),
            EndKind::Task | EndKind::Group => end_dialog(&listed),
        };
        let data = self.ui.global::<OverlayData<'_>>();
        // the dialog takes the keyboard from the menu or the list
        self.ui.invoke_hold_keyboard();
        flow::show_confirm(&data, asked.kind, &dialog);
        self.state.borrow_mut().flow.overlay = Overlay::Confirm(asked);
        self.render();
    }

    pub(super) fn gone(&self) {
        self.toast(PROCESS_GONE);
        self.services.engine.sample_now();
    }

    pub(super) fn end_blocked(&self, request: EndRequest, blocked: Blocked) {
        let asked = self.state.borrow_mut().flow.answered(request);
        let Some(asked) = asked else {
            self.end_blocked_after_confirm(request, blocked);
            return;
        };
        flow::hide(&self.ui.global::<OverlayData<'_>>());
        match blocked {
            Blocked::Gone => self.gone(),
            Blocked::Refused(refusal) => self.refuse(&asked.name, refusal),
            Blocked::Failed => self.toast(&format!("Couldn't end {}.", asked.name)),
        }
        if !matches!(blocked, Blocked::Refused(_)) {
            self.focus_list();
        }
    }

    /// Everything confirmed turned out to be gone or could not be ended.
    fn end_blocked_after_confirm(&self, request: EndRequest, blocked: Blocked) {
        let name = self.state.borrow_mut().flow.ending.remove(&request);
        let Some(name) = name else {
            return;
        };
        match blocked {
            Blocked::Gone => self.gone(),
            Blocked::Refused(refusal) => {
                self.abandon_overlay();
                self.refuse(&name, refusal);
            }
            Blocked::Failed => self.toast(&format!("Couldn't end {name}.")),
        }
    }

    /// The confirm button of the shown dialog: the only way anything is ended.
    pub(super) fn confirmed(&self) {
        let request = {
            let mut state = self.state.borrow_mut();
            match std::mem::take(&mut state.flow.overlay) {
                Overlay::Confirm(asked) => {
                    state.flow.ending.insert(asked.request, asked.name);
                    Some(asked.request)
                }
                other => {
                    state.flow.overlay = other;
                    None
                }
            }
        };
        if let Some(request) = request {
            self.services.engine.confirm_end(request);
            self.dialog_closed();
        }
    }

    pub(super) fn open_task_manager(&self) {
        let offered = matches!(
            self.state.borrow().flow.overlay,
            Overlay::Refused { task_manager: true }
        );
        if offered {
            self.services.engine.open_task_manager();
            self.cancelled();
        }
    }

    /// Any way out of the dialog other than its confirm button.
    pub(super) fn cancelled(&self) {
        self.abandon_overlay();
        self.dialog_closed();
    }

    fn dialog_closed(&self) {
        flow::hide(&self.ui.global::<OverlayData<'_>>());
        self.focus_list();
        self.render();
    }

    pub(super) fn ended(&self, request: EndRequest, ended: usize, not_ended: usize) {
        let name = self.state.borrow_mut().flow.ending.remove(&request);
        let Some(name) = name else {
            return;
        };
        if let Some(message) = end_result(&name, ended, not_ended) {
            self.toast(&message);
        }
        self.services.engine.sample_now();
    }
}
