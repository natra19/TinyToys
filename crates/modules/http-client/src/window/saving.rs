//! Saving a tab into its collection, and a file that is not what the tab read. Nothing is
//! written over a change made outside without the user's word.

use tt_http::model::Request;
use tt_http::store::files::literal_secret_headers;
use tt_http::store::{CollectionDir, Expected, FileError, Loaded, RelPath, Stamp, StoreError};

use super::Inner;
use super::asking::{Ask, Question};
use super::books::failure;
use super::state::{Dialog, DiskNote, Response, Session};
use crate::collections::save::{Move, keep_secrets};
use crate::trust::local::Shared;
use crate::trust::text;

const HEADER_SECRET: &str =
    "This header puts a secret into the file. Use a secret variable or the Auth tab.";
const NO_ID: &str = "This collection has no id, so the secret can't be kept. Use a variable.";

/// How a tab's request goes to disk.
#[derive(Clone, Copy)]
pub(crate) enum Write {
    /// Only over what was read.
    Over(Stamp),
    /// `Overwrite file`.
    Anyway,
    /// `Save again` for a removed file.
    Again,
}

enum Saved {
    Done(Stamp, Box<Request>),
    /// The disk has another version.
    Changed(Box<Option<Loaded<Request>>>),
    Removed,
    Refused(String),
}

/// Takes literal secrets out of `request` and stores them before any file is written.
pub(super) fn kept_secrets(
    request: &mut Request,
    before: Option<&Request>,
    shared: &Shared,
    store: &tt_http::store::local::LocalStore<crate::adapters::Dpapi>,
    at: &Move<'_>,
) -> Result<(), String> {
    let mut held = shared.lock();
    let mut secrets = held.secrets.clone();
    let unchanged = request.auth.clone();
    if !keep_secrets(request, before.map(|b| &b.auth), &mut secrets, at) {
        return Err(NO_ID.to_owned());
    }
    // a literal became a reference, or a value was copied into another collection
    let changed = request.auth != unchanged || (at.from != at.to && at.from.is_some());
    if changed {
        // the value must be safe before the file stops holding it
        store
            .save_secrets(&secrets)
            .map_err(|_| super::SAVE_FAILED.to_owned())?;
        held.secrets = secrets;
    }
    Ok(())
}

fn refused(error: StoreError) -> Saved {
    Saved::Refused(failure(&error))
}

fn write(dir: &CollectionDir, path: &RelPath, request: Request, how: Write) -> Saved {
    let done = match how {
        Write::Over(stamp) => dir.save(path, &request, Expected::Unchanged(stamp)),
        Write::Anyway => dir.save(path, &request, Expected::Overwrite),
        Write::Again => dir.save_again(path, &request),
    };
    match done {
        Ok(stamp) => Saved::Done(stamp, Box::new(request)),
        Err(StoreError::Changed { .. }) => Saved::Changed(Box::new(dir.read(path).ok())),
        Err(StoreError::Removed) => Saved::Removed,
        Err(error) => refused(error),
    }
}

impl Inner {
    /// `Ctrl+S`.
    pub(crate) fn save(&self) -> bool {
        if self.state.borrow().settings_open {
            self.save_settings(None, false);
            return true;
        }
        if self.state.borrow().env_open {
            self.save_environment(None);
            return true;
        }
        let (key, stamp, disk, newer) = {
            let state = self.state.borrow();
            let tab = state.current();
            (tab.key, tab.draft.stamp, tab.disk, tab.newer)
        };
        match (stamp, disk) {
            (None, _) => self.open_save_form(key),
            (_, DiskNote::Removed) => self.ask_removed(key),
            (Some(stamp), _) => {
                if let Some(format) = newer {
                    let message = FileError::Newer(format).to_string();
                    self.state.borrow_mut().tab().say(message, true);
                } else {
                    self.write_tab(key, Write::Over(stamp));
                }
            }
        }
        true
    }

    pub(crate) fn write_tab(&self, key: u64, how: Write) {
        let (root, path, draft, before) = {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            // one write at a time: the next one starts from the stamp this one leaves
            if tab.saving {
                tab.save_again = true;
                return;
            }
            let (Some(root), Some(path)) = (tab.draft.collection.clone(), tab.draft.path.clone())
            else {
                return;
            };
            (root, path, tab.draft.clone(), tab.base.clone())
        };
        let Some(dir) = self
            .state
            .borrow()
            .books
            .get(&root)
            .map(|book| book.dir.clone())
        else {
            return;
        };
        let collection = self.key_of(&root);
        if let Some(tab) = self.state.borrow_mut().by_key(key) {
            tab.saving = true;
        }
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let mut request = draft.request.clone();
                let at = Move {
                    from: collection.as_ref(),
                    to: collection.as_ref(),
                    typed: draft.typed_secret,
                };
                let saved = match kept_secrets(&mut request, before.as_ref(), &shared, &store, &at)
                {
                    Ok(()) => write(&dir, &path, request, how),
                    Err(reason) => Saved::Refused(reason),
                };
                (saved, draft.request, std::sync::Arc::new(dir.load()), dir)
            },
            move |window, (saved, written, tree, dir)| {
                window.saved(key, saved, &written);
                if let Some(book) = window.state.borrow_mut().books.get_mut(dir.root()) {
                    book.tree = tree;
                }
                window.state.borrow_mut().check_tabs();
                window.after_save(key);
                window.refresh_environment();
                window.save_tabs();
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    /// Writes again if `Ctrl+S` came during the write, else closes the tab that waits.
    pub(super) fn after_save(&self, key: u64) {
        let (again, close) = {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            let done = tab.disk == DiskNote::Same;
            let again = std::mem::take(&mut tab.save_again) && done && tab.draft.unsaved;
            let close = tab.close_after_save && !again;
            if close {
                tab.close_after_save = false;
            }
            let close = close && done && !tab.draft.unsaved;
            (again.then_some(tab.draft.stamp).flatten(), close)
        };
        if let Some(stamp) = again {
            self.write_tab(key, Write::Over(stamp));
        } else if close {
            let at = self.state.borrow().tabs.iter().position(|t| t.key == key);
            if let Some(at) = at {
                self.close_tab(Some(at));
            }
        }
    }

    /// `sent` is the request as the tab held it when the save began.
    fn saved(&self, key: u64, saved: Saved, sent: &Request) {
        match saved {
            Saved::Done(stamp, request) => {
                let mut state = self.state.borrow_mut();
                let Some(tab) = state.by_key(key) else { return };
                tab.saving = false;
                let warning = !literal_secret_headers(&request.headers).is_empty();
                tab.draft.stamp = Some(stamp);
                tab.base = Some((*request).clone());
                tab.disk = DiskNote::Same;
                // edits made while it was written stay, and stay unsaved
                if tab.draft.request == *sent {
                    tab.draft.request = *request;
                    tab.draft.unsaved = false;
                    tab.draft.typed_secret = false;
                }
                tab.draft.preview = false;
                if warning {
                    tab.say(HEADER_SECRET, true);
                } else {
                    tab.message.clear();
                }
            }
            Saved::Changed(disk) => {
                if let Some(tab) = self.state.borrow_mut().by_key(key) {
                    tab.saving = false;
                    tab.disk = DiskNote::Changed;
                }
                self.ask_conflict(key, disk.map(|loaded| loaded.model));
            }
            Saved::Removed => {
                if let Some(tab) = self.state.borrow_mut().by_key(key) {
                    tab.saving = false;
                    tab.disk = DiskNote::Removed;
                }
                self.ask_removed(key);
            }
            Saved::Refused(reason) => {
                if let Some(tab) = self.state.borrow_mut().by_key(key) {
                    tab.saving = false;
                    tab.say(reason, true);
                }
            }
        }
    }

    pub(crate) fn ask_conflict(&self, tab: u64, disk: Option<Request>) {
        let line = |request: &Request| {
            format!(
                "{} {}",
                text::name(&request.method),
                text::shown(&request.url, 160)
            )
        };
        let mine = self
            .state
            .borrow_mut()
            .by_key(tab)
            .map(|tab| line(&tab.draft.request));
        let Some(mine) = mine else { return };
        let disk = disk.map_or_else(|| "Can't be read".to_owned(), |request| line(&request));
        self.put_question(Question {
            title: "This file changed on disk".to_owned(),
            rows: vec![("On disk", disk), ("In this tab", mine)],
            text: "Nothing was written.".to_owned(),
            buttons: vec![
                ("load", "Load from disk"),
                ("overwrite", "Overwrite file"),
                ("copy", "Save as a copy"),
            ],
            ask: Ask::Conflict { tab },
        });
    }

    pub(crate) fn ask_removed(&self, tab: u64) {
        let path = self
            .state
            .borrow_mut()
            .by_key(tab)
            .and_then(|tab| tab.draft.path.as_ref().map(|p| text::path(&p.to_string())));
        let Some(path) = path else { return };
        self.put_question(Question {
            title: "This file was removed from disk.".to_owned(),
            rows: vec![("File", path)],
            text: String::new(),
            buttons: vec![("close", "Close tab"), ("again", "Save again")],
            ask: Ask::Removed { tab },
        });
    }

    /// The disk's version of what the active tab could not follow, asked when the window gets
    /// the keyboard or the tab is chosen.
    pub(crate) fn ask_about_disk(&self) {
        let (key, disk, model, busy) = {
            let state = self.state.borrow();
            let tab = state.current();
            let model = tab.draft.collection.as_ref().and_then(|root| {
                let node = state.books.get(root)?.request(tab.draft.path.as_ref()?)?;
                node.file.as_ref().ok().map(|file| file.model.clone())
            });
            let busy = !matches!(state.dialog, Dialog::None);
            (tab.key, tab.disk, model, busy)
        };
        if busy {
            return;
        }
        match disk {
            DiskNote::Changed => self.ask_conflict(key, model),
            DiskNote::Removed => self.ask_removed(key),
            DiskNote::Same => {}
        }
    }

    pub(crate) fn answer_conflict(&self, key: u64, button: &str) {
        match button {
            "load" => self.load_from_disk(key),
            "overwrite" => self.write_tab(key, Write::Anyway),
            "copy" => self.save_copy(key),
            _ => {}
        }
    }

    fn load_from_disk(&self, key: u64) {
        {
            let mut state = self.state.borrow_mut();
            let Some(tab) = state.by_key(key) else { return };
            tab.draft.unsaved = false;
            tab.message.clear();
        }
        self.reload();
    }

    fn save_copy(&self, key: u64) {
        let found = self.state.borrow_mut().by_key(key).and_then(|tab| {
            let path = tab.draft.path.as_ref()?;
            let root = tab.draft.collection.clone()?;
            let name = format!("{} copy", tab.draft.request.name);
            Some((root, path.parent(), name))
        });
        if let Some((root, folder, name)) = found {
            self.save_new(key, root, folder, name);
        }
    }

    /// Closing a tab that is waiting frees its request thread.
    pub(crate) fn cancel_tab(&self, key: u64) {
        if let Some(tab) = self.state.borrow_mut().by_key(key)
            && let Response::Waiting(waiting) = &tab.response
        {
            waiting.cancel.cancel();
        }
        self.stop_signing(key);
        self.drop_questions(key);
    }

    /// Cancels what runs or waits in every tab that is about to be removed.
    pub(crate) fn cancel_tabs(&self, goes: impl Fn(&Session) -> bool) {
        let keys: Vec<u64> = self
            .state
            .borrow()
            .tabs
            .iter()
            .filter(|tab| goes(tab))
            .map(|tab| tab.key)
            .collect();
        for key in keys {
            self.cancel_tab(key);
        }
    }
}
