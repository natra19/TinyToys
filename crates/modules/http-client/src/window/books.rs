//! Opening, loading and changing collections. Every file operation runs on the disk thread and
//! ends in a fresh tree, against which the open tabs are checked.

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, PoisonError};

use tt_http::store::local::{CollectionState, PathData};
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, RelPath, Stamp, StoreError, Tree};

use super::Inner;
use super::environment_data::KeptData;
use super::state::{DiskNote, Session, State};
use crate::collections::{Book, Books, Target, stem};
use crate::environments::editor::Which;
use crate::trust::local::{self, own_key};

pub(crate) const NOT_A_COLLECTION: &str = "This folder has no collection.toml.";

/// A collection read from disk.
pub(crate) fn open_book(
    path: &Path,
    stored: Option<&CollectionState>,
) -> Result<Book, tt_http::store::ops::OpenError> {
    let dir = CollectionDir::open(path, tt_win::atomic_file::move_new)?;
    let tree = Arc::new(dir.load());
    let expanded: BTreeSet<String> = match stored {
        Some(stored) => stored.expanded.iter().cloned().collect(),
        // opened just now: its first level shows
        None => [RelPath::root().to_string()].into(),
    };
    Ok(Book {
        dir,
        tree,
        expanded,
        environment: stored.and_then(|stored| stored.environment.clone()),
    })
}

/// The collections stored as open, and those whose folder is gone.
pub(crate) fn open_all(stored: &[CollectionState]) -> Books {
    let mut books = Books::default();
    for entry in stored {
        match open_book(Path::new(&entry.path), Some(entry)) {
            Ok(book) if books.get(book.root()).is_none() => books.list.push(book),
            Ok(_) => {}
            Err(_) => books.missing.push(entry.path.clone()),
        }
    }
    books
}

fn plain(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

fn stored_of(books: &Books) -> Vec<CollectionState> {
    let mut open: Vec<CollectionState> = books
        .list
        .iter()
        .map(|book| CollectionState {
            path: plain(book.root()),
            environment: book.environment.clone(),
            expanded: book.expanded.iter().cloned().collect(),
        })
        .collect();
    open.extend(books.missing.iter().map(|path| CollectionState {
        path: path.clone(),
        ..CollectionState::default()
    }));
    open
}

/// A file as a rename found and left it.
pub(crate) struct Rewritten {
    pub(crate) before: Stamp,
    pub(crate) after: Stamp,
    pub(crate) name: String,
    /// For a request.
    pub(crate) model: Option<tt_http::model::Request>,
}

/// What a file operation changed, for the tabs that show it.
pub(crate) enum Change {
    Nothing,
    /// A new request, to be opened.
    Created(RelPath),
    /// A new environment, to be chosen and shown.
    Environment(RelPath),
    Moved {
        from: RelPath,
        to: RelPath,
        /// Set when a rename also wrote the file's title.
        rewritten: Option<Box<Rewritten>>,
    },
}

/// Why an operation did nothing, in the app's words.
pub(crate) fn failure(error: &StoreError) -> String {
    match error {
        StoreError::Exists => "A file with this name already exists.".to_owned(),
        StoreError::TooDeep => "Folders nest at most 10 deep.".to_owned(),
        StoreError::TooLarge => "The collection is too large.".to_owned(),
        StoreError::NotAllowed => "This can't be done with this item.".to_owned(),
        StoreError::Outside => "The path leads out of the collection.".to_owned(),
        StoreError::Removed => "This file was removed from disk.".to_owned(),
        StoreError::Changed { .. } => "This file changed on disk".to_owned(),
        StoreError::File(error) => {
            let line = error.to_string();
            if line.ends_with('.') {
                line
            } else {
                format!("Couldn't save the file: {line}.")
            }
        }
        StoreError::Io(_) | StoreError::LocalData(_) => super::SAVE_FAILED.to_owned(),
    }
}

/// Takes a tab off its file: it stays as an unsaved request.
fn detach(tab: &mut Session) {
    tab.draft.collection = None;
    tab.draft.path = None;
    tab.draft.stamp = None;
    tab.draft.preview = false;
    tab.draft.unsaved = !tab.draft.is_pristine();
    tab.base = None;
    tab.disk = DiskNote::Same;
    tab.newer = None;
}

/// The picker and the editor follow the renamed environment.
fn follow_environment(
    state: &mut State,
    root: &Path,
    from: &RelPath,
    to: &RelPath,
    rewritten: Option<&Rewritten>,
) {
    if let Some(book) = state.books.get_mut(root)
        && book.environment.as_deref() == Some(stem(from.name()))
    {
        book.environment = Some(stem(to.name()).to_owned());
    }
    // a response still shown was captured into the environment under its old name
    for tab in &mut state.tabs {
        if tab.draft.collection.as_deref() == Some(root)
            && let Some((_, environment)) = &mut tab.holder
            && environment == stem(from.name())
        {
            stem(to.name()).clone_into(environment);
        }
    }
    let Some(editor) = state
        .env
        .as_mut()
        .filter(|e| e.root.as_deref() == Some(root))
    else {
        return;
    };
    if editor.which != Which::File(from.clone()) {
        return;
    }
    editor.which = Which::File(to.clone());
    if let Some(file) = rewritten {
        editor.title.clone_from(&file.name);
        if let Some(stamp) = &editor.stamp {
            let mut stamp = stamp.lock().unwrap_or_else(PoisonError::into_inner);
            if *stamp == file.before {
                *stamp = file.after;
            }
        }
    }
}

impl State {
    /// Compares the tabs with the tree just loaded. A tab without edits follows its file.
    pub(crate) fn check_tabs(&mut self) {
        for tab in &mut self.tabs {
            let (Some(root), Some(path)) = (&tab.draft.collection, &tab.draft.path) else {
                continue;
            };
            let Some(book) = self.books.get(root) else {
                detach(tab);
                continue;
            };
            let Some(node) = book.request(path) else {
                tab.disk = DiskNote::Removed;
                continue;
            };
            match &node.file {
                Ok(file) if tab.draft.stamp == Some(file.stamp) => {
                    tab.disk = DiskNote::Same;
                    tab.newer = file.newer;
                    if tab.base.is_none() {
                        tab.base = Some(file.model.clone());
                    }
                }
                Ok(file) if !tab.draft.unsaved => {
                    tab.draft.request = file.model.clone();
                    tab.draft.stamp = Some(file.stamp);
                    tab.base = Some(file.model.clone());
                    tab.disk = DiskNote::Same;
                    tab.newer = file.newer;
                    tab.draft.typed_secret = false;
                    tab.serial += 1;
                }
                Ok(_) => tab.disk = DiskNote::Changed,
                Err(error) => {
                    tab.disk = DiskNote::Changed;
                    tab.message = crate::collections::cannot_read(path.name(), error);
                    tab.warning = true;
                }
            }
        }
    }
}

impl Inner {
    pub(crate) fn save_local(&self) {
        // what is held is still empty until then, and would replace the files
        if !self.state.borrow().loaded {
            return;
        }
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || local::save(&store, &shared),
            |window, saved| {
                if !saved {
                    window.services.context.show_notice(super::SAVE_FAILED);
                }
            },
        );
        self.services.desktop.disk(job);
    }

    /// Remembers what is open and expanded.
    pub(crate) fn save_open(&self) {
        let open = stored_of(&self.state.borrow().books);
        self.local.lock().state.open = open;
        self.save_local();
    }

    /// Reads every collection again: after a change, and when the window gets the keyboard.
    pub(crate) fn reload(&self) {
        let dirs: Vec<CollectionDir> = self
            .state
            .borrow()
            .books
            .list
            .iter()
            .map(|book| book.dir.clone())
            .collect();
        if dirs.is_empty() {
            return;
        }
        let job = self.job(
            move || {
                dirs.into_iter()
                    .map(|dir| (Arc::new(dir.load()), dir))
                    .collect::<Vec<_>>()
            },
            |window, trees| window.loaded(trees),
        );
        self.services.desktop.disk(job);
    }

    pub(crate) fn loaded(&self, trees: Vec<(Arc<Tree>, CollectionDir)>) {
        {
            let mut state = self.state.borrow_mut();
            for (tree, dir) in trees {
                if let Some(book) = state.books.get_mut(dir.root()) {
                    book.tree = tree;
                }
            }
            state.check_tabs();
        }
        self.refresh_environment();
        self.refresh_settings();
        self.sync();
    }

    /// Runs one change of a collection's files, then reads it again.
    pub(crate) fn operate(
        &self,
        root: &Path,
        work: impl FnOnce(&CollectionDir, &mut dyn PathData) -> Result<Change, StoreError>
        + Send
        + 'static,
    ) {
        let Some((dir, key)) = self
            .state
            .borrow()
            .books
            .get(root)
            .map(|book| (book.dir.clone(), book.key()))
        else {
            return;
        };
        let own = own_key(key.clone(), root);
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let (done, touched) = {
                    let mut kept = shared.lock();
                    let mut data = KeptData {
                        store: &store,
                        key: key.as_ref(),
                        own: own.as_ref(),
                        kept: &mut kept,
                        touched: false,
                    };
                    (work(&dir, &mut data), data.touched)
                };
                if touched {
                    // a failure leaves the old files; the next save tries again
                    local::save(&store, &shared);
                    local::save_cookies(&store, &shared);
                }
                (done, Arc::new(dir.load()), dir)
            },
            |window, (done, tree, dir)| {
                let mut created = None;
                let mut environment = None;
                match done {
                    Ok(Change::Environment(path)) => environment = Some(path),
                    Ok(Change::Created(path)) => {
                        created = Some(Target::Request(dir.root().into(), path));
                    }
                    Ok(change) => window.changed(dir.root(), change),
                    Err(error) => {
                        window.state.borrow_mut().tab().say(failure(&error), true);
                    }
                }
                let root = dir.root().to_owned();
                window.loaded(vec![(tree, dir)]);
                if let Some(target) = created {
                    window.open_request(&target, true);
                    window.sync();
                }
                if let Some(path) = environment {
                    window.environment_created(&root, path);
                    window.sync();
                }
                window.save_open();
                window.save_tabs();
            },
        );
        self.services.desktop.disk(job);
    }

    fn changed(&self, root: &Path, change: Change) {
        let Change::Moved {
            from,
            to,
            rewritten,
        } = change
        else {
            return;
        };
        let mut state = self.state.borrow_mut();
        for tab in &mut state.tabs {
            if tab.draft.collection.as_deref() != Some(root) {
                continue;
            }
            let Some(path) = &tab.draft.path else {
                continue;
            };
            let Some(new) = path.moved(&from, &to) else {
                continue;
            };
            // the rename wrote the new title into the file itself
            if let Some(file) = rewritten.as_ref().filter(|_| *path == from) {
                tab.draft.request.name.clone_from(&file.name);
                // only if the tab had read what the rename rewrote: a change made outside
                // stays a change
                if tab.draft.stamp == Some(file.before) {
                    tab.draft.stamp = Some(file.after);
                    tab.base.clone_from(&file.model);
                } else if let Some(base) = &mut tab.base {
                    base.name.clone_from(&file.name);
                }
            }
            tab.draft.path = Some(new);
        }
        state.follow_settings(root, &from, &to);
        let environment = from.parts().len() == 2 && from.parts()[0] == "environments";
        if environment {
            follow_environment(&mut state, root, &from, &to, rewritten.as_deref());
        }
        if let Some(book) = state.books.get_mut(root) {
            book.expanded = book
                .expanded
                .iter()
                .map(|folder| {
                    RelPath::parse(folder)
                        .and_then(|path| path.moved(&from, &to))
                        .map_or_else(|| folder.clone(), |new| new.to_string())
                })
                .collect();
        }
    }

    /// The key of a collection's secrets.
    pub(crate) fn key_of(&self, root: &Path) -> Option<CollectionKey> {
        self.state.borrow().books.get(root).and_then(Book::key)
    }
}
