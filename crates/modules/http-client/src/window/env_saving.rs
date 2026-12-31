//! Writing the edited environment: by itself, after typing stops or when it is left.

use super::Inner;
use super::asking::{After, Ask, Question};
use super::books::failure;
use super::desktop::TimerKind;
use super::environment_data::KeptData;
use crate::adapters::Dpapi;
use crate::environments::editor::{Editor, Which};
use crate::trust::local::Shared;
use crate::trust::text;
use std::path::Path;
use std::sync::PoisonError;
use std::time::Duration;
use tt_http::store::local::LocalStore;
use tt_http::store::trust::CollectionKey;
use tt_http::store::{CollectionDir, Expected, RelPath, Stamp, StoreError};

const SAVE_AFTER: Duration = Duration::from_millis(800);

impl Inner {
    /// Something was typed into the table: written once the typing stops.
    pub(super) fn environment_typed(&self) {
        let me = self.me.clone();
        self.services.desktop.arm(
            TimerKind::Environment,
            SAVE_AFTER,
            Box::new(move || {
                Self::run(&me, |window| {
                    window.save_environment(None);
                    window.sync();
                });
            }),
        );
    }

    /// Writes what is not written yet, before the table is left.
    pub(crate) fn flush_environment(&self) {
        let waiting = self.state.borrow().env.as_ref().is_some_and(|e| e.unsaved);
        if waiting {
            self.save_environment(None);
        }
    }

    /// `then`: what waits for the file to be written.
    pub(crate) fn save_environment(&self, then: Option<After>) {
        // nothing is written over the local files before they were read
        if !self.state.borrow().loaded {
            return;
        }
        self.services.desktop.disarm(TimerKind::Environment);
        let Some(editor) = self.state.borrow().env.clone() else {
            return;
        };
        if editor.is_local() {
            editor.keep(&mut self.local.lock().secrets, &CollectionKey::globals());
            self.written_now(&editor);
            self.save_local();
            if let Some(then) = then {
                self.proceed(then);
            }
        } else if let Which::File(rel) = editor.which.clone() {
            // a folder or a collection is edited in its settings
            self.write_environment(editor, rel, false, then);
        }
    }

    /// The table counts as written; what is typed from here on does not.
    fn written_now(&self, written: &Editor) {
        self.state.borrow_mut().env_failed = false;
        self.with_editor(|e| {
            if e.root == written.root && e.which == written.which {
                e.unsaved = false;
                for name in written.stored_after() {
                    if !e.stored.contains(&name) {
                        e.stored.push(name);
                    }
                }
            }
        });
    }

    pub(crate) fn write_environment(
        &self,
        editor: Editor,
        rel: RelPath,
        overwrite: bool,
        then: Option<After>,
    ) {
        let (Some(root), Some(stamp)) = (editor.root.clone(), editor.stamp.clone()) else {
            return;
        };
        let Some(dir) = self
            .state
            .borrow()
            .books
            .get(&root)
            .map(|book| book.dir.clone())
        else {
            self.services.context.show_notice(super::SAVE_FAILED);
            return;
        };
        self.written_now(&editor);
        self.state.borrow_mut().env_writing += 1;
        let key = self.key_of(&root);
        let store = self.store.clone();
        let shared = self.local.clone();
        let job = self.job(
            move || {
                // the values are safe before the file says they are secret
                let kept = key.as_ref().map(|key| {
                    let mut held = shared.lock();
                    let mut secrets = held.secrets.clone();
                    editor.keep(&mut secrets, key);
                    let saved = store.save_secrets(&secrets);
                    if saved.is_ok() {
                        held.secrets = secrets;
                    }
                    saved
                });
                let done = match kept {
                    Some(Err(error)) => Err(StoreError::LocalData(error)),
                    None if editor.rows.iter().any(|r| r.secret && !r.value.is_empty()) => {
                        Err(StoreError::NotAllowed)
                    }
                    _ => {
                        // writes come one after another: this is what the last one left
                        let mut stamp = stamp.lock().unwrap_or_else(PoisonError::into_inner);
                        let expected = if overwrite {
                            Expected::Overwrite
                        } else {
                            Expected::Unchanged(*stamp)
                        };
                        dir.save(&rel, &editor.model(), expected)
                            .inspect(|new| *stamp = *new)
                    }
                };
                (done, editor, std::sync::Arc::new(dir.load()), dir)
            },
            |window, (done, written, tree, dir)| {
                if let Some(book) = window.state.borrow_mut().books.get_mut(dir.root()) {
                    book.tree = tree;
                }
                window.environment_written(done, written, then);
                window.sync();
            },
        );
        self.services.desktop.disk(job);
    }

    fn environment_written(
        &self,
        done: Result<Stamp, StoreError>,
        written: Editor,
        then: Option<After>,
    ) {
        {
            let mut state = self.state.borrow_mut();
            state.env_writing = state.env_writing.saturating_sub(1);
        }
        let Err(error) = done else {
            self.refresh_environment();
            if let Some(then) = then {
                self.proceed(then);
            }
            return;
        };
        self.state.borrow_mut().env_failed = true;
        self.with_editor(|e| {
            if e.root == written.root && e.which == written.which {
                e.unsaved = true;
            }
        });
        match error {
            StoreError::Changed { .. } => self.put_question(Question {
                title: "This file changed on disk".to_owned(),
                rows: vec![("Environment", text::name(&written.title))],
                text: "Nothing was written to the file.".to_owned(),
                buttons: vec![
                    ("overwrite", "Overwrite file"),
                    ("load", "Load from disk"),
                    ("cancel", "Cancel"),
                ],
                ask: Ask::EnvironmentConflict(Box::new(written)),
            }),
            error => self.services.context.show_notice(failure(&error)),
        }
    }

    pub(crate) fn answer_environment_conflict(&self, written: Editor, button: &str) {
        let Which::File(rel) = written.which.clone() else {
            return;
        };
        let shown = self
            .state
            .borrow()
            .env
            .clone()
            .filter(|e| e.root == written.root && e.which == written.which);
        match button {
            "overwrite" => self.write_environment(shown.unwrap_or(written), rel, true, None),
            "load" if shown.is_some() => {
                self.state.borrow_mut().env_failed = false;
                self.show_environment(&Which::File(rel), written.root);
            }
            _ => {}
        }
    }

    /// Whether closing an environment's collection `root` (`None`: the window) has to wait: for
    /// a write on its way, or for the answer about changes that could not be written.
    pub(crate) fn ask_unsaved_environment(&self, root: Option<&Path>, then: After) -> bool {
        let (title, writing) = {
            let state = self.state.borrow();
            let editor = state.env.as_ref().filter(|e| e.unsaved);
            let title = editor
                .filter(|e| root.is_none_or(|root| e.root.as_deref() == Some(root)))
                .map(|e| text::name(&e.title));
            (title, state.env_writing > 0)
        };
        let failed = self.state.borrow().env_failed;
        match title {
            Some(title) if failed => self.put_question(Question {
                title: "Save the environment's changes?".to_owned(),
                rows: vec![("Environment", title)],
                text: "They are lost otherwise.".to_owned(),
                buttons: vec![
                    ("save", "Save"),
                    ("discard", "Don't save"),
                    ("cancel", "Cancel"),
                ],
                ask: Ask::Unsaved(then),
            }),
            Some(_) => self.save_environment(Some(then)),
            None if writing => {
                // the writes are done in order: after this one
                let job = self.job(|| (), |window, ()| window.proceed(then));
                self.services.desktop.disk(job);
            }
            None => return self.ask_unsaved_settings(root, then),
        }
        true
    }

    pub(crate) fn answer_unsaved(&self, then: After, button: &str) {
        match button {
            "save" => self.save_environment(Some(then)),
            "discard" => {
                self.state.borrow_mut().env = None;
                self.proceed(then);
            }
            _ => {}
        }
    }

    pub(super) fn proceed(&self, then: After) {
        match then {
            After::CloseWindow => self.close_requested(),
            After::CloseCollection(root) => self.close_collection(&root),
        }
    }

    /// The window is dropped with the tool: nothing can be asked any more. The file is written
    /// if it did not change; else the edits go into a new environment beside it.
    pub(crate) fn save_environment_on_close(&self) {
        let Some(editor) = self.state.borrow().env.clone().filter(|e| e.unsaved) else {
            return;
        };
        let (Which::File(rel), Some(stamp), Some(root)) = (
            editor.which.clone(),
            editor.stamp.clone(),
            editor.root.clone(),
        ) else {
            self.save_environment(None);
            return;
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
        let key = self.key_of(&root);
        let store = self.store.clone();
        let shared = self.local.clone();
        self.services.desktop.disk(Box::new(move || {
            let stamp = *stamp.lock().unwrap_or_else(PoisonError::into_inner);
            keep_at_exit(&dir, &rel, editor, stamp, key.as_ref(), &store, &shared);
        }));
    }
}

fn keep_at_exit(
    dir: &CollectionDir,
    rel: &RelPath,
    mut editor: Editor,
    stamp: Stamp,
    key: Option<&CollectionKey>,
    store: &LocalStore<Dpapi>,
    shared: &Shared,
) {
    if dir
        .save(rel, &editor.model(), Expected::Unchanged(stamp))
        .is_err()
    {
        let mut model = editor.model();
        model.name = format!("{} (unsaved)", model.name);
        let made = {
            let mut held = shared.lock();
            let mut data = KeptData {
                store,
                key,
                own: key,
                kept: &mut held,
                touched: false,
            };
            dir.create_environment(&model, &mut data)
        };
        match made {
            Ok(made) => {
                // the original's values stay as they are
                editor.which = Which::File(made.path);
                editor.stored.clear();
            }
            Err(error) => {
                tracing::warn!(%error, "unsaved environment changes were not kept");
                return;
            }
        }
    }
    let Some(key) = key else { return };
    let mut held = shared.lock();
    editor.keep(&mut held.secrets, key);
    if let Err(error) = store.save_secrets(&held.secrets) {
        tracing::warn!(%error, "secrets not stored");
    }
}
