//! Opening, creating and closing collections.

use super::Inner;
use super::asking::{After, Ask, Question};
use super::books::{NOT_A_COLLECTION, failure, open_book};
use super::state::Session;
use crate::adapters;
use crate::collections::{Book, Target};
use crate::trust::text;
use std::path::{Path, PathBuf};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, StoreError};

impl Inner {
    /// Adds the collection at `path`, or selects it if it is open.
    pub(crate) fn open_collection(&self, path: PathBuf) {
        let job = self.job(
            move || open_book(&path, None),
            |window, opened| window.opened(opened),
        );
        self.services.desktop.disk(job);
    }

    pub(crate) fn opened(&self, opened: Result<Book, tt_http::store::ops::OpenError>) {
        use tt_http::store::ops::OpenError;
        let book = match opened {
            Ok(book) => book,
            Err(error) => {
                let message = match error {
                    OpenError::NotACollection => NOT_A_COLLECTION.to_owned(),
                    other => other.to_string(),
                };
                self.state.borrow_mut().tab().say(message, true);
                self.sync();
                return;
            }
        };
        let root = book.root().to_owned();
        let known = self.state.borrow().books.get(&root).is_some();
        let key = book.key();
        self.drop_missing(root.clone());
        {
            let mut state = self.state.borrow_mut();
            if !known {
                state.books.list.push(book);
            }
            state.books.selected = Some(Target::Collection(root.clone()));
        }
        // `Is this the collection that was at <old path>?`
        if let Some(key) = key.filter(|_| !known) {
            self.ask_moved(root, key);
        }
        self.save_open();
        self.sync();
    }

    /// A collection opened under another spelling of a path listed as missing is that one.
    /// Asked of the file system, off the UI thread: a missing path is the likely dead share.
    pub(super) fn drop_missing(&self, root: PathBuf) {
        let missing = self.state.borrow().books.missing.clone();
        if missing.is_empty() {
            return;
        }
        let job = self.job(
            move || {
                missing
                    .into_iter()
                    .filter(|path| Path::new(path).canonicalize().ok().as_ref() == Some(&root))
                    .collect::<Vec<_>>()
            },
            |window, found| {
                if found.is_empty() {
                    return;
                }
                let mut state = window.state.borrow_mut();
                state.books.missing.retain(|path| !found.contains(path));
                drop(state);
                window.save_open();
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    /// Whether an old folder is gone is asked of the file system: a dead network share takes
    /// long, so neither the UI thread nor the lock waits for it.
    fn ask_moved(&self, root: PathBuf, key: CollectionKey) {
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let secrets = shared.lock().secrets.clone();
                secrets.moved_from(&key)
            },
            move |window, old| {
                let Some(old) = old else { return };
                window.put_question(Question {
                    title: "Is this the collection that was moved?".to_owned(),
                    rows: vec![("Was at", text::path(&old))],
                    text: "Is this the collection that was at that path? Its secrets would be \
                           used here."
                        .to_owned(),
                    buttons: vec![("yes", "Yes, keep its secrets"), ("no", "No")],
                    ask: Ask::Adopt { root, old },
                });
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    pub(crate) fn adopt(&self, root: &Path, old: &str) {
        let key = self.state.borrow().books.get(root).and_then(Book::key);
        let Some(key) = key else { return };
        let old = old.to_owned();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                // the slow answer about a share that is gone, before the lock is taken
                let gone = !Path::new(&old).exists();
                if shared.lock().secrets.adopt(&old, &key, gone) {
                    None
                } else if gone {
                    Some("Secrets not taken over: this folder already has its own.")
                } else {
                    Some("Secrets not taken over: the old folder is still there.")
                }
            },
            |window, refused| {
                match refused {
                    None => window.save_local(),
                    Some(why) => window.state.borrow_mut().tab().say(why, true),
                }
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    /// Detaches what has edits, closes the rest and forgets the collection.
    pub(crate) fn close_collection(&self, root: &Path) {
        if self.ask_unsaved_environment(Some(root), After::CloseCollection(root.to_owned())) {
            return;
        }
        let goes =
            |tab: &Session| tab.draft.collection.as_deref() == Some(root) && !tab.draft.unsaved;
        self.cancel_tabs(goes);
        {
            let mut state = self.state.borrow_mut();
            state.tabs.retain(|tab| !goes(tab));
            if state.tabs.is_empty() {
                let key = state.next_key();
                state
                    .tabs
                    .push(Session::new(key, crate::request::Draft::default()));
            }
            state.active = state.active.min(state.tabs.len() - 1);
            state.books.list.retain(|book| book.root() != root);
            state.books.selected = None;
            if state
                .env
                .as_ref()
                .is_some_and(|e| e.root.as_deref() == Some(root))
            {
                state.env = None;
            }
            state.env_open = false;
            state.settings_open = false;
            if state.settings.as_ref().is_some_and(|s| s.root == root) {
                state.settings = None;
            }
            state.check_tabs();
        }
        self.save_open();
        self.save_tabs();
        self.sync();
    }

    /// `name` under the folder for new collections.
    pub(crate) fn create_collection(&self, name: String) {
        let parent = self.collections_parent();
        let Some(parent) = parent else {
            self.services.context.show_notice(super::SAVE_FAILED);
            return;
        };
        let job = self.job(
            move || {
                CollectionDir::create(
                    &parent,
                    &name,
                    adapters::random(),
                    tt_win::atomic_file::move_new,
                )
                .map(|dir| dir.root().to_owned())
                .and_then(|root| open_book(&root, None).map_err(|_| StoreError::Removed))
            },
            |window, made| match made {
                Ok(book) => window.opened(Ok(book)),
                Err(error) => {
                    window.state.borrow_mut().tab().say(failure(&error), true);
                    window.sync();
                }
            },
        );
        self.services.desktop.disk(job);
    }
}
