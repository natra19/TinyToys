//! Which environment is shown and chosen.

use super::Inner;
use crate::collections::stem;
use crate::environments::editor::{Editor, Which};
use std::path::{Path, PathBuf};
use tt_http::store::local::is_shared;

impl Inner {
    /// The collection of the active request; `None` for one that is not saved yet.
    pub(crate) fn tab_root(&self) -> Option<PathBuf> {
        let state = self.state.borrow();
        let root = state.current().draft.collection.as_deref()?;
        state.books.get(root).map(|book| book.root().to_owned())
    }

    /// The environment in effect for requests of `root` (`None`: those not saved yet), if it
    /// is still there: the stem of a file of the collection, or a shared one's id.
    pub(crate) fn active_id(&self, root: Option<&Path>) -> Option<String> {
        let chosen = match root {
            Some(root) => {
                let state = self.state.borrow();
                let book = state.books.get(root)?;
                let id = book.environment.clone()?;
                if !is_shared(&id) {
                    return book.environment_node().map(|_| id);
                }
                id
            }
            None => self.local.lock().state.unsaved_environment.clone()?,
        };
        let there = self
            .local
            .lock()
            .secrets
            .shared_environment(&chosen)
            .is_some();
        there.then_some(chosen)
    }

    /// The collection the environments view lists.
    pub(crate) fn environment_root(&self) -> Option<PathBuf> {
        let state = self.state.borrow();
        let own = state.current().draft.collection.clone();
        let preferred = if state.env_open {
            state.env_root.as_deref()
        } else {
            own.as_deref()
        };
        state
            .books
            .context(preferred)
            .map(|book| book.root().to_owned())
    }

    fn editor_of(&self, which: &Which, root: Option<&Path>) -> Option<Editor> {
        match which {
            Which::Globals => Some(Editor::of_globals(&self.local.lock().secrets)),
            Which::Shared(id) => Editor::of_shared(id, &self.local.lock().secrets),
            // the settings have their own view
            Which::Folder(_) => None,
            Which::File(rel) => {
                let state = self.state.borrow();
                let book = state.books.get(root?)?;
                let node = book.tree.environments.iter().find(|e| e.path == *rel)?;
                let file = node.file.as_ref().ok()?;
                Some(Editor::of_file(
                    book.root().to_owned(),
                    rel.clone(),
                    &file.model,
                    file.stamp,
                    book.key().as_ref(),
                    &self.local.lock().secrets,
                ))
            }
        }
    }

    pub(super) fn show_environment(&self, which: &Which, root: Option<PathBuf>) {
        let editor = self
            .editor_of(which, root.as_deref())
            .unwrap_or_else(|| Editor::of_globals(&self.local.lock().secrets));
        self.state.borrow_mut().env = Some(editor);
    }

    /// Reads the shown environment again if what is stored is no longer what it shows. A table
    /// with changes of its own is left alone.
    pub(crate) fn refresh_environment(&self) {
        let Some(shown) = self.state.borrow().env.clone().filter(|e| !e.unsaved) else {
            return;
        };
        let fresh = self.editor_of(&shown.which, shown.root.as_deref());
        let same = fresh.as_ref().is_some_and(|fresh| {
            let sorted = |editor: &Editor| {
                let mut model = editor.model();
                model.variables.sort_by(|a, b| a.name.cmp(&b.name));
                model
            };
            sorted(fresh) == sorted(&shown)
        });
        if !same {
            self.show_environment(&shown.which, shown.root);
        }
    }

    /// The environment in effect for the active request, else what there is to show.
    fn first_shown(&self) -> Which {
        let tab_root = self.tab_root();
        let root = self.environment_root();
        let active = self.active_id(tab_root.as_deref().or(root.as_deref()));
        if let Some(id) = active.as_deref().filter(|id| is_shared(id)) {
            return Which::Shared(id.to_owned());
        }
        let state = self.state.borrow();
        let book = root.as_deref().and_then(|root| state.books.get(root));
        let files = book.map_or(&[][..], |book| &book.tree.environments[..]);
        let file = files
            .iter()
            .find(|e| Some(stem(e.path.name())) == active.as_deref())
            .or_else(|| files.first());
        if let Some(node) = file {
            return Which::File(node.path.clone());
        }
        let first = self
            .local
            .lock()
            .secrets
            .shared_environments()
            .first()
            .cloned();
        first.map_or(Which::Globals, |shared| Which::Shared(shared.id))
    }

    /// Shows the environments view, on `which` of the collection `root`.
    pub(crate) fn open_environments(&self, which: Option<Which>, root: Option<PathBuf>) {
        self.flush_environment();
        // what had the keyboard is about to be hidden, and would swallow the next shortcut
        if !self.state.borrow().env_open {
            self.ui.invoke_hold_keyboard();
        }
        let root = root.or_else(|| self.environment_root());
        {
            let mut state = self.state.borrow_mut();
            state.env_root.clone_from(&root);
            state.env_open = true;
            state.settings_open = false;
            state.history.open = false;
            state.drawer_open = false;
        }
        let which = which.unwrap_or_else(|| self.first_shown());
        self.show_environment(&which, root);
    }

    /// `Ctrl+Shift+G`.
    pub(crate) fn toggle_environments(&self) -> bool {
        if self.state.borrow().env_open {
            self.state.borrow_mut().env_open = false;
            self.ui.invoke_hold_keyboard();
            return true;
        }
        self.open_environments(None, None);
        true
    }

    /// `at` in the menu: the collection's environments, the shared ones, then `None`.
    pub(super) fn choose_environment(&self, at: usize) {
        let root = self.tab_root();
        let mut ids: Vec<Option<String>> = {
            let state = self.state.borrow();
            let book = root.as_deref().and_then(|root| state.books.get(root));
            let files = book.map_or(&[][..], |book| &book.tree.environments[..]);
            files
                .iter()
                .map(|e| Some(stem(e.path.name()).to_owned()))
                .collect()
        };
        ids.extend(
            self.local
                .lock()
                .secrets
                .shared_environments()
                .iter()
                .map(|shared| Some(shared.id.clone())),
        );
        ids.push(None);
        if let Some(id) = ids.get(at) {
            self.set_active(root.as_deref(), id.clone());
        }
    }

    pub(super) fn set_active(&self, root: Option<&Path>, id: Option<String>) {
        match root {
            Some(root) => {
                if let Some(book) = self.state.borrow_mut().books.get_mut(root) {
                    book.environment = id;
                }
                self.save_open();
            }
            None => {
                self.local.lock().state.unsaved_environment = id;
                self.save_local();
            }
        }
    }

    /// `Use this environment` of the view.
    pub(super) fn use_shown_environment(&self) {
        let shown = self.state.borrow().env.as_ref().map(|e| e.which.clone());
        match shown {
            Some(Which::File(rel)) => {
                let root = self.environment_root();
                self.set_active(root.as_deref(), Some(stem(rel.name()).to_owned()));
            }
            Some(Which::Shared(id)) => self.set_active(self.tab_root().as_deref(), Some(id)),
            _ => {}
        }
    }
}
