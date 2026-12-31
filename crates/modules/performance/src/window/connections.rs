//! The Connections tab. The model builds a row only when the list asks for it, and a new
//! sample changes rows in place, so the scroll position stays.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use slint::{ComponentHandle, Model, ModelNotify, ModelRc, ModelTracker, SharedString};
use tt_core::perf::{Endpoint, Protocol};

use super::Inner;
use super::find::Wanted;
use crate::connections::{
    COLUMNS, Entry, NO_OWNER, NO_UDP_END, Status, address, address_and_port, address_tip,
    copy_text, count_word, protocol_text, state_text,
};
use crate::format::MISSING;
use crate::rules::PROCESS_GONE;
use crate::ui::{ConnData, ConnKey, ConnRow, ConnStatus};

/// The shown rows.
#[derive(Default)]
pub(crate) struct Rows {
    entries: RefCell<Vec<Entry>>,
    notify: ModelNotify,
}

impl Rows {
    fn replace(&self, new: &[Entry]) {
        let (old, changed) = {
            let mut entries = self.entries.borrow_mut();
            let changed: Vec<usize> = entries
                .iter()
                .zip(new)
                .enumerate()
                .filter_map(|(at, (old, new))| (old != new).then_some(at))
                .collect();
            let old = entries.len();
            new.clone_into(&mut entries);
            (old, changed)
        };
        for at in changed {
            self.notify.row_changed(at);
        }
        if new.len() > old {
            self.notify.row_added(old, new.len() - old);
        } else if old > new.len() {
            self.notify.row_removed(new.len(), old - new.len());
        }
    }
}

impl Model for Rows {
    type Data = ConnRow;

    fn row_count(&self) -> usize {
        self.entries.borrow().len()
    }

    fn row_data(&self, row: usize) -> Option<ConnRow> {
        self.entries.borrow().get(row).map(conn_row)
    }

    fn model_tracker(&self) -> &dyn ModelTracker {
        &self.notify
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
}

fn conn_row(entry: &Entry) -> ConnRow {
    let e: &Endpoint = &entry.endpoint;
    let missing = || SharedString::from(MISSING);
    let udp = e.protocol == Protocol::Udp;
    let no_end = if udp { NO_UDP_END } else { "" };
    let remote = e.remote.map_or_else(missing, |r| address(r).into());
    let remote_port = e
        .remote
        .map_or_else(missing, |r| r.port().to_string().into());
    let combined = e
        .remote
        .map_or_else(missing, |r| address_and_port(r).into());
    let state: SharedString = e.state.map_or_else(missing, |s| state_text(s).into());
    let process = entry
        .owner
        .as_ref()
        .map_or_else(missing, |o| o.name.as_ref().into());
    let owner_tip = if entry.owner.is_some() { "" } else { NO_OWNER };
    let local = address(e.local);
    let protocol = protocol_text(e.protocol);
    let label = spoken(entry, protocol, &local);
    let description = [no_end, owner_tip]
        .into_iter()
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    ConnRow {
        protocol: protocol.into(),
        local: local.into(),
        local_tip: address_tip(e.local).into(),
        local_port: e.local.port().to_string().into(),
        remote,
        remote_port,
        remote_combined: combined,
        remote_tip: e.remote.map_or(no_end, address_tip).into(),
        state,
        state_tip: no_end.into(),
        pid: e.pid.to_string().into(),
        process,
        process_tip: owner_tip.into(),
        label: label.into(),
        description: description.into(),
    }
}

fn spoken(entry: &Entry, protocol: &str, local: &str) -> String {
    let e = &entry.endpoint;
    let mut parts = vec![format!("{protocol}, local {local} port {}", e.local.port())];
    if let Some(remote) = e.remote {
        parts.push(format!("remote {} port {}", address(remote), remote.port()));
    }
    if let Some(state) = e.state {
        parts.push(state_text(state).to_owned());
    }
    parts.push(format!("PID {}", e.pid));
    parts.push(match &entry.owner {
        Some(owner) => owner.name.to_string(),
        None => "no process".to_owned(),
    });
    parts.join(", ")
}

impl Inner {
    pub(super) fn connect_connections(&self) {
        let rows: Rc<Rows> = self.state.borrow().conn_rows.clone();
        self.ui
            .global::<ConnData<'_>>()
            .set_rows(ModelRc::from(rows));
    }

    pub(super) fn render_connections(&self) {
        let mut state = self.state.borrow_mut();
        let state = &mut *state;
        state.conns.hold.frozen = state.freeze.frozen();
        state.conns.rebuild(Instant::now());
        let list = &state.conns;
        state.conn_rows.replace(list.shown());
        let data = self.ui.global::<ConnData<'_>>();
        data.set_selected(list.selected_index().map_or(-1, |at| at as i32));
        let sort = list.sort();
        data.set_sort_column(sort.column as i32);
        data.set_sort_descending(sort.descending);
        data.set_listening(list.listening());
        let status = list.status();
        data.set_status(match status {
            Status::Loading => ConnStatus::Loading,
            Status::Failed => ConnStatus::Failed,
            Status::Empty => ConnStatus::Empty,
            Status::NoMatch => ConnStatus::NoMatch,
            Status::Rows => ConnStatus::Rows,
        });
        data.set_partly(list.incomplete());
        let counted = !matches!(status, Status::Loading | Status::Failed);
        let count = list.shown().len();
        data.set_count(if counted {
            count.to_string().into()
        } else {
            SharedString::new()
        });
        data.set_count_word(if counted { count_word(count) } else { "" }.into());
    }

    pub(super) fn conn_filter(&self, text: &str) {
        self.state.borrow_mut().conns.set_filter(text);
        self.render_connections();
    }

    pub(super) fn conn_listening(&self, listening: bool) {
        self.state.borrow_mut().conns.set_listening(listening);
        self.render_connections();
    }

    pub(super) fn conn_sort(&self, column: i32) {
        let column = usize::try_from(column).ok().and_then(|c| COLUMNS.get(c));
        if let Some(&column) = column {
            self.state.borrow_mut().conns.choose_sort(column);
            self.render_connections();
        }
    }

    pub(super) fn conn_select(&self, row: i32) {
        if let Ok(row) = usize::try_from(row) {
            self.state.borrow_mut().conns.select(row);
            self.render_connections();
        }
    }

    pub(super) fn conn_pointer(&self, over: bool) {
        self.state.borrow_mut().conns.hold.pointer_over_list = over;
    }

    pub(super) fn conn_retry(&self) {
        self.state.borrow_mut().conns.retrying();
        self.services.engine.retry_failed();
        self.services.engine.sample_now();
        self.render_connections();
    }

    /// `Show process`: Processes with the owner of the selected row.
    pub(super) fn conn_show(&self) {
        let owner = {
            let state = self.state.borrow();
            let selected = state.conns.selected();
            selected.map(|entry| entry.owner.as_ref().map(|o| o.identity))
        };
        match owner {
            Some(Some(identity)) => self.reveal_process(Wanted::Identity(identity)),
            Some(None) => self.toast(PROCESS_GONE),
            None => {}
        }
    }

    pub(super) fn focus_connections(&self) {
        let data = self.ui.global::<ConnData<'_>>();
        data.set_focus_serial(data.get_focus_serial() + 1);
    }

    pub(super) fn conn_key(&self, key: ConnKey) {
        let (count, at) = {
            let mut state = self.state.borrow_mut();
            state.conns.hold.last_list_key = Some(Instant::now());
            (
                state.conns.shown().len() as i32,
                state.conns.selected_index().map(|at| at as i32),
            )
        };
        let page = self.ui.global::<ConnData<'_>>().get_page_rows().max(1);
        let delta = match key {
            ConnKey::Up => -1,
            ConnKey::Down => 1,
            ConnKey::PageUp => -page,
            ConnKey::PageDown => page,
            ConnKey::Home => i32::MIN / 2,
            ConnKey::End => i32::MAX / 2,
            ConnKey::Enter => return self.conn_show(),
            ConnKey::Copy => {
                let text = self.state.borrow().conns.selected().map(copy_text);
                if let Some(text) = text {
                    self.services.engine.copy(text);
                }
                return;
            }
        };
        if count == 0 {
            return;
        }
        let next = match at {
            Some(at) => at.saturating_add(delta).clamp(0, count - 1),
            None if matches!(key, ConnKey::End) => count - 1,
            None => 0,
        };
        self.conn_select(next);
        let data = self.ui.global::<ConnData<'_>>();
        data.set_reveal_row(next);
        data.set_reveal_serial(data.get_reveal_serial() + 1);
    }
}
