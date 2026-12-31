//! The list: selection, expansion, its keys and the details panel it opens.

use std::time::Instant;

use slint::ComponentHandle;
use slint::platform::WindowEvent;

use super::Inner;
use crate::format::copy_text;
use crate::list::{RowId, RowKind};
use crate::ui::{ListKey, ProcData};

impl Inner {
    pub(super) fn row_at(&self, index: i32) -> Option<RowId> {
        let state = self.state.borrow();
        let index = usize::try_from(index).ok()?;
        state.procs.view.rows.get(index).map(|r| r.id.clone())
    }

    pub(super) fn select_row(&self, index: i32) {
        let Some(id) = self.row_at(index) else {
            return;
        };
        self.state.borrow_mut().procs.chosen.select(Some(id));
        self.render();
        self.follow_selection();
    }

    /// Reads the details of the process the open panel shows.
    pub(super) fn follow_selection(&self) {
        let wanted = {
            let state = self.state.borrow();
            match state.procs.selected_row().map(|r| &r.id) {
                Some(RowId::Process(identity))
                    if state.details_open
                        && state.details.as_ref().is_none_or(|d| d.0 != *identity) =>
                {
                    Some(*identity)
                }
                _ => None,
            }
        };
        if let Some(identity) = wanted {
            self.services.engine.read_details(identity);
        }
    }

    pub(super) fn toggle_row(&self, index: i32) {
        if let Some(id) = self.row_at(index) {
            self.state.borrow_mut().procs.toggle(&id);
            self.render();
        }
    }

    pub(super) fn double_clicked(&self, index: i32) {
        self.select_row(index);
        match self.row_at(index) {
            Some(RowId::Group(_)) => self.toggle_row(index),
            Some(RowId::Process(_)) => self.open_details(),
            None => {}
        }
    }

    pub(super) fn open_details(&self) {
        {
            let mut state = self.state.borrow_mut();
            if state.procs.selected_row().is_none() {
                return;
            }
            state.details_open = true;
            state.details = None;
        }
        self.render();
        self.follow_selection();
    }

    pub(super) fn close_details(&self) {
        self.state.borrow_mut().details_open = false;
        self.ui.invoke_hold_keyboard();
        self.focus_list();
        self.render();
    }

    pub(super) fn details_button(&self) {
        if self.state.borrow().details_open {
            self.close_details();
        } else {
            self.open_details();
        }
    }

    pub(super) fn focus_list(&self) {
        let data = self.ui.global::<ProcData<'_>>();
        data.set_focus_serial(data.get_focus_serial() + 1);
    }

    /// A focused element that disappears leaves no element with the keyboard, and then no key
    /// reaches the window. A key only the window takes tells; the list or the rail gets it back.
    pub(super) fn keep_keyboard(&self) {
        self.ui.set_probed(false);
        let text = self.ui.get_probe_key();
        self.ui
            .window()
            .dispatch_event(WindowEvent::KeyPressed { text });
        if !self.ui.get_probed() {
            self.take_keyboard();
        }
    }

    pub(super) fn pointer_over(&self, over: bool) {
        self.state.borrow_mut().procs.hold.pointer_over_list = over;
    }

    pub(super) fn list_key(&self, key: ListKey) {
        self.state.borrow_mut().procs.hold.last_list_key = Some(Instant::now());
        match key {
            ListKey::Up => self.move_by(-1),
            ListKey::Down => self.move_by(1),
            ListKey::PageUp => self.move_by(-self.page()),
            ListKey::PageDown => self.move_by(self.page()),
            ListKey::Home => self.move_by(i32::MIN / 2),
            ListKey::End => self.move_by(i32::MAX / 2),
            ListKey::Left => self.collapse(),
            ListKey::Right => self.expand(),
            ListKey::Enter => self.enter(),
            ListKey::Delete => self.end_requested(false),
            ListKey::DeleteTree => self.end_requested(true),
            ListKey::Copy => self.copy_row(),
            // the list asks for the menu with its place
            ListKey::Menu => {}
        }
    }

    pub(super) fn page(&self) -> i32 {
        self.ui.global::<ProcData<'_>>().get_page_rows().max(1)
    }

    pub(super) fn selected_index(&self) -> Option<i32> {
        let state = self.state.borrow();
        state.procs.view.selected.map(|at| at as i32)
    }

    pub(super) fn move_by(&self, delta: i32) {
        let count = self.state.borrow().procs.view.rows.len() as i32;
        if count == 0 {
            return;
        }
        let next = self
            .selected_index()
            .map_or(0, |at| at.saturating_add(delta).clamp(0, count - 1));
        self.select_row(next);
        let data = self.ui.global::<ProcData<'_>>();
        data.set_reveal_row(next);
        data.set_reveal_serial(data.get_reveal_serial() + 1);
    }

    pub(super) fn selected_kind(&self) -> Option<(i32, RowKind)> {
        let at = self.selected_index()?;
        let state = self.state.borrow();
        Some((at, state.procs.selected_row()?.kind))
    }

    pub(super) fn collapse(&self) {
        match self.selected_kind() {
            Some((at, RowKind::Group { expanded: true, .. })) => self.toggle_row(at),
            // a member goes to its group
            Some((at, RowKind::Member)) => {
                let group = {
                    let state = self.state.borrow();
                    state.procs.view.rows[..at as usize]
                        .iter()
                        .rposition(|r| matches!(r.kind, RowKind::Group { .. }))
                };
                if let Some(group) = group {
                    self.select_row(group as i32);
                }
            }
            _ => {}
        }
    }

    pub(super) fn expand(&self) {
        match self.selected_kind() {
            Some((
                at,
                RowKind::Group {
                    expanded: false, ..
                },
            )) => self.toggle_row(at),
            Some((_, RowKind::Group { expanded: true, .. })) => self.move_by(1),
            _ => {}
        }
    }

    pub(super) fn enter(&self) {
        match self.selected_kind() {
            Some((at, RowKind::Group { .. })) => self.toggle_row(at),
            Some(_) => self.open_details(),
            None => {}
        }
    }

    pub(super) fn copy_row(&self) {
        let text = {
            let state = self.state.borrow();
            state.procs.selected_row().map(copy_text)
        };
        if let Some(text) = text {
            self.services.engine.copy(text);
        }
    }
}
