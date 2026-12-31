//! History: what a finished request leaves, and the list of it.

use std::time::Duration;

use slint::ComponentHandle;
use tt_http::model::Auth;
use tt_http::store::limits::check_request;
use tt_http::store::local::Sent;

use super::Inner;
use crate::adapters;
use crate::ui::HttpData;

impl Inner {
    pub(super) fn record(
        &self,
        request: tt_http::model::Request,
        status: Option<u16>,
        size: u64,
        elapsed: Duration,
        body: Option<Vec<u8>>,
        max: usize,
    ) {
        let store = self.store.clone();
        let when_ms = adapters::now_ms();
        let job = self.job(
            move || {
                let api_key = match &request.auth {
                    Auth::ApiKey {
                        name, placement, ..
                    } => Some((name.as_str(), *placement)),
                    _ => None,
                };
                let sent = Sent {
                    when_ms,
                    request: &request,
                    api_key,
                    status,
                    duration_ms: u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX),
                    size,
                    body: body.as_deref(),
                };
                let added = store.add_history(&sent, max);
                if let Err(error) = &added {
                    tracing::warn!(%error, "history not written");
                }
            },
            |window, ()| {
                if window.state.borrow().history.open {
                    window.load_history();
                }
            },
        );
        self.services.desktop.disk(job);
    }

    pub(crate) fn load_history(&self) {
        let store = self.store.clone();
        let job = self.job(
            move || store.load_history(),
            |window, loaded| {
                window.file_notice(loaded.notice);
                window.state.borrow_mut().history.entries = loaded.value;
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    pub(crate) fn toggle_history(&self) -> bool {
        let open = {
            let mut state = self.state.borrow_mut();
            state.history.open ^= true;
            state.history.selected = 0;
            state.drawer_open = false;
            state.history.open
        };
        if open {
            let kept = self.stored.borrow().history;
            self.ui.global::<HttpData<'_>>().set_history_on(kept);
            self.load_history();
            self.sync();
            self.ui.invoke_focus_history();
        } else {
            self.ui.invoke_hold_keyboard();
        }
        true
    }

    pub(crate) fn history_move(&self, by: i32) -> bool {
        let shown = self.history_lines().len() as i32;
        let mut state = self.state.borrow_mut();
        let selected = state.history.selected as i32 + by;
        state.history.selected = selected.clamp(0, (shown - 1).max(0)) as usize;
        true
    }

    pub(crate) fn history_open(&self, at: usize) -> bool {
        let Some(id) = self.history_lines().get(at).map(|line| line.id) else {
            return true;
        };
        let draft = self
            .state
            .borrow()
            .history
            .entries
            .iter()
            .find(|entry| entry.id == id)
            .and_then(crate::history::open);
        if let Some(Err(over)) = draft.as_ref().map(|draft| check_request(&draft.request)) {
            self.toast(&format!("Couldn't open that entry: {over}."));
            return true;
        }
        match draft {
            Some(draft) => {
                let pristine = self.state.borrow().current().draft.is_pristine();
                if pristine {
                    let mut state = self.state.borrow_mut();
                    state.history.open = false;
                    state.tab().draft = draft;
                } else {
                    self.new_tab(draft);
                }
                self.ui.invoke_hold_keyboard();
                true
            }
            None => {
                self.toast("Couldn't open that entry.");
                true
            }
        }
    }

    pub(crate) fn clear_history(&self) {
        let store = self.store.clone();
        let job = self.job(
            move || store.clear_history(),
            |window, cleared| {
                if let Err(error) = cleared {
                    tracing::warn!(%error, "history not cleared");
                    window.toast("Couldn't clear the history.");
                }
                window.load_history();
            },
        );
        self.services.desktop.disk(job);
    }
}
