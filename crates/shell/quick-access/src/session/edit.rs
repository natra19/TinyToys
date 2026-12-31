//! Changing the board (Undo, Locate), saving it, the status and the error bar.

use std::sync::PoisonError;
use std::time::Duration;

use tt_core::quick_access::{Board, ItemRef, Target};

use super::Session;
use crate::state::{Card, State};
use crate::store::{SaveError, Store};

/// How long the status beside the views stays.
const STATUS_SHOWN: Duration = Duration::from_millis(5500);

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

    pub(crate) fn show_error(&self, message: String) {
        *self.error.borrow_mut() = message;
        self.render();
    }

    pub(crate) fn remember_failed_save(&self, board: Board) {
        *self.failed_save.borrow_mut() = Some(board);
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

    /// Hands the board to a worker, updating the cache on the UI thread immediately so a
    /// close and reopen while the write is still running never drops the edit.
    pub(super) fn save(&self) {
        let Some(board) = self.state.borrow().as_ref().map(|s| s.board().clone()) else {
            return;
        };
        *self.failed_save.borrow_mut() = None;
        self.queue_save(board);
    }

    /// Retries a save that failed earlier in this session (called on close).
    pub(super) fn retry_save(&self) {
        if let Some(board) = self.failed_save.borrow_mut().take() {
            self.queue_save(board);
        }
    }

    fn queue_save(&self, board: Board) {
        let Some(inner) = self.inner.upgrade() else {
            return;
        };
        let meta = self.store_meta.get();
        let _rev = inner.begin_save(self.id, board, meta);
        let queue = inner.save_queue.clone();
        let folder = inner.host.data_dir();
        let relay = inner.relay();
        inner.desktop.spawn(Box::new(move || {
            // The writer lock keeps all disk writes in order across openings.
            let mut writer = queue.writer.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(fresh) = queue
                .next_store
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
            {
                *writer = Some(fresh);
            }
            let store =
                writer.get_or_insert_with(|| Store::from_cached(&folder, meta.0, meta.1, meta.2));
            let taken = queue
                .pending
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take();
            let Some((taken_rev, board, owner_id)) = taken else {
                drop(writer);
                relay(Box::new(|inner| inner.finish_save_noop()));
                return;
            };
            let saved = store.save(&board);
            let stamp = saved.is_ok().then(|| store.current_stamp()).flatten();
            drop(writer);
            match saved {
                Ok(()) => {
                    relay(Box::new(move |inner| {
                        inner.finish_save_ok(taken_rev, stamp);
                    }));
                }
                Err(SaveError::Removed) => {
                    relay(Box::new(move |inner| {
                        inner.finish_save_removed(owner_id, taken_rev);
                    }));
                }
                Err(error) => {
                    tracing::warn!(%error, "the layout was not saved");
                    relay(Box::new(move |inner| {
                        inner.finish_save_err(owner_id, taken_rev, board);
                    }));
                }
            }
        }));
    }
}
