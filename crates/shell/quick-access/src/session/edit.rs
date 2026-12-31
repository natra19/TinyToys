//! Changing the board (Undo, Locate), saving it, the status and the error bar.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use tt_core::quick_access::text;
use tt_core::quick_access::{Board, ItemRef, Target};

use super::Session;
use crate::state::{Card, State};
use crate::store::{SaveError, Store};

/// How long the status beside the views stays.
const STATUS_SHOWN: Duration = Duration::from_millis(5500);

/// The file of this session and the newest board not yet written to it.
#[derive(Default)]
pub(crate) struct Saving {
    store: std::cell::RefCell<Option<Arc<Mutex<Store>>>>,
    latest: Arc<Mutex<Option<Board>>>,
}

impl Saving {
    pub(super) fn set_store(&self, store: Arc<Mutex<Store>>) {
        *self.store.borrow_mut() = Some(store);
    }
}

impl Session {
    /// Gives the keyboard back to what is in front: the picker and a name keep it.
    pub(super) fn refocus(&self) {
        let (busy, open) = self
            .state
            .borrow()
            .as_ref()
            .map_or((false, false), |state| {
                let busy = state.picker.is_some() || state.rename.is_some();
                (busy, state.open.is_some())
            });
        if busy {
        } else if open {
            self.ui.invoke_focus_board();
        } else {
            self.ui.invoke_focus_filter();
        }
    }

    /// What just happened, beside the views, for a while.
    pub(super) fn say(&self, message: &str) {
        message.clone_into(&mut self.message.borrow_mut());
        self.render();
        if message.is_empty() {
            return self.message_timer.stop();
        }
        let this = self.this.clone();
        self.message_timer
            .start(slint::TimerMode::SingleShot, STATUS_SHOWN, move || {
                if let Some(session) = this.upgrade() {
                    session.message.borrow_mut().clear();
                    session.render();
                }
            });
    }

    /// Runs an edit; writes and reports only if it changed the board.
    pub(super) fn edit_board(&self, edit: impl FnOnce(&mut State) -> Option<String>) {
        if self.read_only.get().is_some() {
            return;
        }
        let outcome = self.change(|state| {
            let before = state.board().clone();
            let message = edit(state);
            (before != *state.board(), message)
        });
        match outcome {
            Some((true, message)) => self.edited(message),
            _ => {
                self.render();
                self.refocus();
            }
        }
    }

    pub(super) fn show_error(&self, message: String) {
        *self.error.borrow_mut() = message;
        self.render();
    }

    pub(super) fn error_cleared(&self) {
        if !self.error.borrow().is_empty() && self.read_only.get().is_none() {
            self.error.borrow_mut().clear();
            self.render();
        }
    }

    pub(super) fn dismiss_error(&self) {
        self.error.borrow_mut().clear();
        self.render();
    }

    /// The board changed: the card closes, the file is written.
    pub(super) fn edited(&self, message: Option<String>) {
        self.change(|state| {
            state.card = None;
            state.settle_selection();
        });
        self.error_cleared();
        self.say(&message.unwrap_or_default());
        self.save();
        self.check_targets();
        self.refocus();
    }

    pub(super) fn card_remove(&self) {
        let card = self.state.borrow().as_ref().and_then(|s| s.card.clone());
        if let Some(Card::Missing { at }) = card {
            self.remove_pin(at);
        }
    }

    pub(super) fn undo(&self) {
        let undone = self.change(|state| {
            state.rename = None;
            state.menu = None;
            state.editor.undo()
        });
        if undone == Some(true) {
            self.edited(None);
        }
    }

    /// Asks for the new place of a missing item.
    pub(super) fn locate(&self, at: ItemRef) {
        // no borrow is held into the branches: they change the state
        let target = self
            .state
            .borrow()
            .as_ref()
            .and_then(|s| Some(s.item(at)?.target.clone()));
        let folder = match target {
            Some(Target::Folder(_)) => true,
            Some(Target::File(_)) => false,
            // an app is found again in the picker
            Some(Target::App(_)) => return self.open_picker(Some(at.group), Some(at)),
            Some(Target::Action(_)) | None => return,
        };
        self.ask_path(folder, move |session, path| {
            let item = session.path_item(folder, &path);
            session.replace_item(at, item);
        });
    }

    /// Hands the board to a worker. A failed write stays pending for the next edit or close.
    pub(super) fn save(&self) {
        let board = self.state.borrow().as_ref().map(|s| s.board().clone());
        let latest = &self.saving.latest;
        *latest.lock().unwrap_or_else(PoisonError::into_inner) = board;
        self.retry_save();
    }

    pub(super) fn retry_save(&self) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let latest = self.saving.latest.clone();
        if latest
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
        {
            return;
        }
        let Some(store) = self.saving.store.borrow().clone() else {
            return;
        };
        let relay = inner.relay();
        let id = self.id;
        inner.desktop.spawn(Box::new(move || {
            // the lock keeps the writes in the order of the edits
            let mut store = store.lock().unwrap_or_else(PoisonError::into_inner);
            let taken = latest.lock().unwrap_or_else(PoisonError::into_inner).take();
            let Some(board) = taken else {
                return;
            };
            let saved = store.save(&board);
            if matches!(saved, Err(SaveError::Removed)) {
                // the popup shows a layout that no longer exists
                relay(Box::new(move |inner| {
                    if let Some(session) = inner.session_of(id) {
                        session.close(super::Close::Keep);
                    }
                }));
                return;
            }
            if let Err(error) = saved {
                tracing::warn!(%error, "the layout was not saved");
                latest
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_or_insert(board);
                relay(Box::new(move |inner| match inner.session_of(id) {
                    Some(session) => session.show_error(text::SAVE_FAILED.to_owned()),
                    None => inner.host.notice(text::SAVE_FAILED.to_owned()),
                }));
            }
        }));
    }
}
