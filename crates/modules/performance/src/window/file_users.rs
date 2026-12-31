//! The "Who is using this file" panel: asking, the answers, and what is done from it.

use std::path::PathBuf;
use std::time::Duration;

use slint::ComponentHandle;
use tt_core::perf::{AppKind, ProcessIdentity};
use tt_core::settings::PerformanceTab;
use tt_win::restart_manager::FileUsersError;

use super::find::Wanted;
use super::freeze::Freeze;
use super::performance::sync;
use super::{Inner, State, actions, native};
use crate::file_users::{Holder, INCOMPLETE, ONLY_FIRST, PICKER_FAILED, Panel};
use crate::list::RowId;
use crate::rules::{Action, Refusal};
use crate::ui::{FileData, FileFocus, FileRow};

impl Inner {
    /// `Ctrl+O` or the button.
    pub(super) fn choose_file(&self) {
        // the picker takes the release of a held Ctrl
        self.change_freeze(Freeze::release);
        let owner = native::handle(self.ui.window()).unwrap_or(0);
        self.services.engine.choose_file(owner);
    }

    pub(super) fn file_chosen(&self, chosen: Result<Option<PathBuf>, ()>) {
        match chosen {
            Ok(Some(path)) => self.check_file(path),
            Ok(None) => {}
            Err(()) => self.toast(PICKER_FAILED),
        }
    }

    /// One dropped file arrives per event, all of one drop before the timer runs.
    pub(super) fn file_dropped(&self, path: PathBuf) {
        let first = {
            let mut state = self.state.borrow_mut();
            state.dropped.push(path);
            state.dropped.len() == 1
        };
        if first {
            let me = self.me.clone();
            slint::Timer::single_shot(Duration::ZERO, move || {
                Self::guarded(&me, |i| i.drop_ended());
            });
        }
    }

    fn drop_ended(&self) {
        let dropped = std::mem::take(&mut self.state.borrow_mut().dropped);
        let several = dropped.len() > 1;
        let Some(first) = dropped.into_iter().next() else {
            return;
        };
        self.abandon_overlay();
        self.check_file(first);
        if several {
            self.toast(ONLY_FIRST);
        }
    }

    fn check_file(&self, path: PathBuf) {
        self.set_tab(PerformanceTab::Processes);
        let panel = Panel::new(path.clone());
        let check = panel.check;
        self.state.borrow_mut().files = Some(panel);
        self.services.engine.file_users(check, path);
        self.render();
        self.focus_file_panel(FileFocus::Again);
    }

    pub(super) fn check_again(&self) {
        let path = {
            let state = self.state.borrow();
            let panel = state.files.as_ref().filter(|p| p.can_check_again());
            panel.map(|p| p.path.clone())
        };
        if let Some(path) = path {
            self.check_file(path);
        }
    }

    pub(super) fn file_users_answered(
        &self,
        check: u64,
        result: Result<Vec<Holder>, FileUsersError>,
    ) {
        let folder = matches!(result, Err(FileUsersError::Folder));
        let mine = {
            let mut state = self.state.borrow_mut();
            let panel = state.files.as_mut();
            panel.is_some_and(|panel| panel.answered(check, result))
        };
        if !mine {
            return;
        }
        self.render();
        if folder {
            self.focus_file_panel(FileFocus::Choose);
        }
    }

    pub(super) fn close_files(&self) {
        self.state.borrow_mut().files = None;
        self.ui.invoke_hold_keyboard();
        self.focus_list();
        self.render();
    }

    fn focus_file_panel(&self, at: FileFocus) {
        let data = self.ui.global::<FileData<'_>>();
        data.set_focus(at);
        data.set_focus_serial(data.get_focus_serial() + 1);
    }

    fn holder_at(&self, row: i32) -> Option<ProcessIdentity> {
        let state = self.state.borrow();
        let holders = state.files.as_ref()?.holders();
        let holder = holders.get(usize::try_from(row).ok()?)?;
        Some(holder.user.identity)
    }

    pub(super) fn show_holder(&self, row: i32) {
        if let Some(identity) = self.holder_at(row) {
            self.reveal_process(Wanted::Identity(identity));
        }
    }

    /// The same rules, dialog and identity check as in the list.
    pub(super) fn end_holder(&self, row: i32) {
        let found = {
            let state = self.state.borrow();
            let holders = state.files.as_ref().map(Panel::holders);
            usize::try_from(row)
                .ok()
                .and_then(|row| holders?.get(row))
                .map(|holder| {
                    let identity = holder.user.identity;
                    let name = state.procs.names_of(identity);
                    let name = name.map_or_else(|| holder.name().to_owned(), |n| n.0);
                    (identity, name, may_end(&state, holder))
                })
        };
        let Some((identity, name, check)) = found else {
            return;
        };
        self.abandon_overlay();
        match check {
            Ok(()) => self.ask_to_end_one(identity, name),
            Err(Refusal::Gone) => self.gone(),
            Err(refusal) => self.refuse(&name, refusal),
        }
    }

    pub(super) fn render_files(&self) {
        let state = self.state.borrow();
        let data = self.ui.global::<FileData<'_>>();
        let shown = state.files.as_ref();
        let open = shown.is_some() && state.view.tab == PerformanceTab::Processes;
        data.set_open(open);
        let Some(panel) = shown else {
            return;
        };
        data.set_path(panel.path.to_string_lossy().as_ref().into());
        data.set_message(panel.message().into());
        data.set_note(if panel.noted() { INCOMPLETE } else { "" }.into());
        data.set_can_again(panel.can_check_again());
        data.set_failed(matches!(
            panel.state,
            crate::file_users::State::Failed(FileUsersError::Windows(_))
        ));
        let rows = panel.holders().iter().map(|holder| {
            let (can_end, reason) = actions::reason(may_end(&state, holder));
            FileRow {
                name: holder.name().into(),
                detail: holder.detail().into(),
                can_end,
                reason: reason.into(),
            }
        });
        sync(&self.file_rows, rows.collect());
    }
}

/// Whether the list's rules allow ending the holder.
fn may_end(state: &State, holder: &Holder) -> Result<(), Refusal> {
    if holder.user.kind == AppKind::Critical {
        return Err(Refusal::Critical);
    }
    let row = RowId::Process(holder.user.identity);
    state.protection.check(&state.procs, &row, Action::EndTask)
}
