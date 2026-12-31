//! Writing the settings of a collection or folder, and not losing their edits.

use std::path::Path;
use std::sync::Arc;

use tt_http::store::{CollectionDir, RelPath, StoreError};

use super::Inner;
use super::asking::{After, Ask, Question};
use super::books::{Change, failure};
use crate::settings::{self, Meta, Settings};
use crate::trust::text;

impl Inner {
    fn dir_of(&self, root: &Path) -> Option<CollectionDir> {
        let state = self.state.borrow();
        state.books.get(root).map(|book| book.dir.clone())
    }

    /// `then`: what waits for the file to be written.
    pub(super) fn save_settings(&self, then: Option<After>, overwrite: bool) {
        // nothing is written over the local files before they were read
        if !self.state.borrow().loaded {
            return;
        }
        let Some(editor) = self.state.borrow().settings.clone() else {
            return;
        };
        if editor.name.trim().is_empty() {
            let message = "A name is needed.";
            self.state.borrow_mut().tab().say(message, true);
            return;
        }
        let Some(dir) = self.dir_of(&editor.root) else {
            self.services.context.show_notice(super::SAVE_FAILED);
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            // one write at a time: the next one starts from what this one leaves
            if state.settings_saving {
                state.settings_queued = true;
                return;
            }
            state.settings_saving = true;
        }
        let key = self.key_of(&editor.root);
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                let done = settings::write(&dir, &editor, overwrite, key.as_ref(), &store, &shared);
                (done, editor, Arc::new(dir.load()), dir)
            },
            |window, (done, sent, tree, dir)| {
                if let Some(book) = window.state.borrow_mut().books.get_mut(dir.root()) {
                    book.tree = tree;
                }
                window.settings_written(done, &sent, then);
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    fn settings_written(
        &self,
        done: Result<Meta, StoreError>,
        sent: &Settings,
        then: Option<After>,
    ) {
        let queued = {
            let mut state = self.state.borrow_mut();
            state.settings_saving = false;
            std::mem::take(&mut state.settings_queued)
        };
        let written = match done {
            Ok(written) => written,
            Err(StoreError::Changed { .. }) => {
                self.put_question(Question {
                    title: "This file changed on disk".to_owned(),
                    rows: Vec::new(),
                    text: "Nothing was written to the file.".to_owned(),
                    buttons: vec![
                        ("overwrite", "Overwrite file"),
                        ("load", "Load from disk"),
                        ("cancel", "Cancel"),
                    ],
                    ask: Ask::SettingsConflict,
                });
                return;
            }
            Err(error) => {
                self.services.context.show_notice(failure(&error));
                return;
            }
        };
        let mut rename = None;
        if let Some(editor) = &mut self.state.borrow_mut().settings
            && editor.root == sent.root
            && editor.folder == sent.folder
        {
            // what was typed during the write stays unsaved
            if editor.auth == sent.auth {
                editor.auth.clone_from(&written.auth);
                editor.typed = false;
            }
            if editor.headers == sent.headers {
                editor.headers.clone_from(&written.headers);
            }
            editor.variables.stored = sent.variables.stored_after();
            editor.variables.unsaved = editor.variables.rows != sent.variables.rows;
            editor.base = written.clone();
            let wanted = sent.name.trim();
            if written.name != wanted {
                rename = Some((
                    editor.root.clone(),
                    editor.folder.clone(),
                    wanted.to_owned(),
                ));
            } else if editor.name == sent.name {
                editor.name.clone_from(&written.name);
            }
        }
        if let Some((root, folder, name)) = rename {
            self.rename_scope(&root, folder, name);
        }
        let again = (self.state.borrow().settings.as_ref())
            .is_some_and(|s| s.variables.unsaved || s.auth != s.base.auth);
        if again && (queued || then.is_some()) {
            self.save_settings(then, false);
            return;
        }
        if let Some(then) = then {
            self.proceed(then);
        }
    }

    /// The name of a folder is also its directory's, as for `Rename` in the tree.
    fn rename_scope(&self, root: &Path, folder: RelPath, name: String) {
        self.operate(root, move |dir, data| {
            let moved = dir.rename(&folder, &name, data)?;
            Ok(Change::Moved {
                from: moved.from,
                to: moved.to,
                rewritten: None,
            })
        });
    }

    pub(super) fn answer_settings_conflict(&self, button: &str) {
        match button {
            "overwrite" => self.save_settings(None, true),
            "load" => {
                let shown = (self.state.borrow().settings.as_ref())
                    .map(|s| (s.root.clone(), s.folder.clone()));
                if let Some((root, folder)) = shown {
                    // the reload of the save that failed already holds what is on disk
                    let _ = self.read_settings(&root, folder);
                }
            }
            _ => {}
        }
    }

    pub(super) fn ask_unsaved_settings(&self, root: Option<&Path>, then: After) -> bool {
        let title = {
            let state = self.state.borrow();
            (state.settings.as_ref())
                .filter(|s| s.unsaved() && root.is_none_or(|root| s.root == root))
                .map(|s| text::name(&s.base.name))
        };
        let Some(title) = title else {
            return false;
        };
        self.put_question(Question {
            title: "Save the settings' changes?".to_owned(),
            rows: vec![("Settings of", title)],
            text: "They are lost otherwise.".to_owned(),
            buttons: vec![
                ("save", "Save"),
                ("discard", "Don't save"),
                ("cancel", "Cancel"),
            ],
            ask: Ask::UnsavedSettings(then),
        });
        true
    }

    pub(super) fn answer_unsaved_settings(&self, then: After, button: &str) {
        match button {
            "save" => self.save_settings(Some(then), false),
            "discard" => {
                {
                    let mut state = self.state.borrow_mut();
                    state.settings = None;
                    state.settings_open = false;
                }
                self.proceed(then);
            }
            _ => {}
        }
    }

    /// The window is dropped with the tool: nothing can be asked any more.
    pub(crate) fn save_settings_on_close(&self) {
        let editor = self
            .state
            .borrow()
            .settings
            .clone()
            .filter(Settings::unsaved);
        let Some(editor) = editor else { return };
        let Some(dir) = self.dir_of(&editor.root) else {
            return;
        };
        let key = self.key_of(&editor.root);
        let store = self.store.clone();
        let shared = self.local.clone();
        self.services.desktop.disk(Box::new(move || {
            match settings::write(&dir, &editor, false, key.as_ref(), &store, &shared) {
                Ok(written) if written.name != editor.name.trim() => {
                    let mut held = shared.lock();
                    let held = &mut *held;
                    let mut data = tt_http::store::local::LocalData {
                        store: &store,
                        key: key.as_ref(),
                        secrets: &mut held.secrets,
                        state: &mut held.state,
                    };
                    if let Err(error) = dir.rename(&editor.folder, editor.name.trim(), &mut data) {
                        tracing::warn!(%error, "not renamed");
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    let meta = Meta {
                        name: editor.name.clone(),
                        auth: editor.auth.clone(),
                        headers: editor.headers.clone(),
                        variables: editor.variables.model().variables,
                    };
                    settings::write_beside(&dir, &editor, meta);
                }
            }
        }));
    }
}
